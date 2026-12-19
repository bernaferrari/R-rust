use super::*;

/// `%in%` — elementwise membership exactly as GNU: match(x, table,
/// nomatch = 0) > 0, so NA in x matches NA in the table bitwise.
pub fn membership_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
) -> EvalResult {
    // Retained primitive IDs have no R wrapper frame.
    let env = heap.packages.base_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    let positions = match_operands(heap, interner, env, left, right, 0, None)?;
    let out: Vec<i32> = positions.iter().map(|p| (*p > 0) as i32).collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

/// GNU's bitwise element keys — NA_real_ and NaN are distinct bit
/// patterns, the string sentinel is its own key, and every comparison is
/// exact: this is what makes NA match NA in the table.
/// GNU's match keys exactly — the numeric path coerces logical and
/// integer keys into the real keyspace so mixed-type matching compares
/// values, never storage types. NA keys unify across numeric types, NaN
/// matches NaN, and negative zero canonicalizes onto positive zero.
fn numeric_match_key(v: f64) -> String {
    if r_core::object::is_na_real(v) {
        "n:NA".to_string()
    } else if v.is_nan() {
        "n:NAN".to_string()
    } else {
        let canon = if v == 0.0 { 0.0 } else { v };
        format!("n:{}", canon.to_bits())
    }
}

/// GNU's encoding-aware character key (`Seql` / `shash` in `unique.c`):
/// pure ASCII and `NA_character_` are encoding-neutral; `UTF-8` and `latin1`
/// normalize into the UTF-8 keyspace so equivalent characters match across
/// encodings (PR#16909); `bytes` compares raw bytes only within `bytes`; and
/// non-ASCII `unknown` strings in C/ASCII locale remain distinct from `UTF-8`
/// and `latin1` (PR#16885).
pub(super) fn string_match_key(
    interner: &SymbolInterner,
    id: r_core::intern::InternedStr,
    native: r_core::locale::NativeEncoding,
) -> String {
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let bytes = interner.string_bytes(id);
    if bytes == b"\0NA" {
        return "s:\0NA".to_string();
    }
    if bytes.is_ascii() {
        return format!("s:{}", interner.string_text(id));
    }
    let hex = |raw: &[u8]| -> String {
        let mut out = String::with_capacity(raw.len() * 2);
        for b in raw {
            use std::fmt::Write;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    };
    match interner.enc_mark(id) {
        EncMark::Bytes => format!("b:{}", hex(bytes)),
        EncMark::Utf8 => match std::str::from_utf8(bytes) {
            Ok(text) => format!("s:{text}"),
            Err(_) => format!("u8:{}", hex(bytes)),
        },
        EncMark::Latin1 => format!("s:{}", r_core::intern::latin1_bytes_text(bytes)),
        EncMark::Unknown => match native {
            NativeEncoding::Utf8 => match std::str::from_utf8(bytes) {
                Ok(text) => format!("s:{text}"),
                Err(_) => format!("un:{}", hex(bytes)),
            },
            NativeEncoding::Latin1 => format!("s:{}", r_core::intern::latin1_bytes_text(bytes)),
            NativeEncoding::Ascii => format!("un:{}", hex(bytes)),
        },
    }
}

pub fn match_keys(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    let native = heap.io.native_encoding;
    match heap.object(value) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| string_match_key(interner, *v, native))
            .collect(),
        Some(RObject::Real(vals)) => vals.iter().map(|v| numeric_match_key(*v)).collect(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    numeric_match_key(f64::from_bits(r_core::object::NA_REAL_BITS))
                } else {
                    numeric_match_key(*v as f64)
                }
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    numeric_match_key(f64::from_bits(r_core::object::NA_REAL_BITS))
                } else {
                    numeric_match_key(*v as f64)
                }
            })
            .collect(),
        Some(RObject::Raw(vals)) => vals
            .iter()
            .map(|&b| numeric_match_key(f64::from(b)))
            .collect(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|z| {
                if r_core::object::is_na_real(z.r) || r_core::object::is_na_real(z.i) {
                    // GNU unique.c: any complex value with an NA real or imag part
                    // hashes as NA_complex_, matching both other NA_complex_ and NA.
                    "n:NA".to_string()
                } else if z.i == 0.0 {
                    numeric_match_key(z.r)
                } else {
                    let part = |v: f64| -> String {
                        if v.is_nan() {
                            "NAN".to_string()
                        } else {
                            let canon = if v == 0.0 { 0.0 } else { v };
                            canon.to_bits().to_string()
                        }
                    };
                    format!("c:{}:{}", part(z.r), part(z.i))
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Coerce one atomic vector into match()'s character keyspace exactly as
/// GNU's common-type rule arranges when either side is character.
fn character_match_keys(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    let native = heap.io.native_encoding;
    let key = |text: String| format!("s:{text}");
    match heap.object(value) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| string_match_key(interner, *v, native))
            .collect(),
        Some(RObject::Raw(vals)) => vals.iter().map(|&b| key(format!("{b:02x}"))).collect(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    key("\0NA".to_string())
                } else {
                    key(v.to_string())
                }
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    key("\0NA".to_string())
                } else {
                    key(if *v != 0 { "TRUE" } else { "FALSE" }.to_string())
                }
            })
            .collect(),
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|v| {
                if v.to_bits() == r_core::object::NA_REAL_BITS {
                    key("\0NA".to_string())
                } else if v.is_nan() {
                    key("NaN".to_string())
                } else {
                    key(r_core::print::format_real_scalar_with_scipen(*v, 15, 0))
                }
            })
            .collect(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|&z| {
                if r_core::object::is_na_real(z.r) || r_core::object::is_na_real(z.i) {
                    key("\0NA".to_owned())
                } else {
                    key(r_core::print::format_complex_scalar_with_scipen(z, 15, 0))
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The shared match engine — bitwise key equality, incomparables never
/// matching, nomatch filling exactly as GNU.
pub fn match_positions(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
    nomatch: i32,
    incomparables: &[String],
) -> Vec<i32> {
    // GNU first coerces both operands to the higher type in the atomic
    // hierarchy. In particular an integer needle matches a character
    // table through as.character() exactly as table-name membership does.
    let character_family = matches!(heap.object(left), Some(RObject::String(_)))
        || matches!(heap.object(right), Some(RObject::String(_)));
    let (lhs, table) = if character_family {
        (
            character_match_keys(heap, interner, left),
            character_match_keys(heap, interner, right),
        )
    } else {
        (
            match_keys(heap, interner, left),
            match_keys(heap, interner, right),
        )
    };
    lhs.iter()
        .map(|v| {
            if incomparables.iter().any(|inc| inc == v) {
                return nomatch;
            }
            match table.iter().position(|tt| tt == v) {
                Some(pos) => (pos + 1) as i32,
                None => nomatch,
            }
        })
        .collect()
}

/// `match(x, table, nomatch, incomparables)` — 1-based first-match
/// positions exactly as GNU: bitwise NA/NaN matching, incomparables
/// excluded, nomatch the no-hit fill.
pub fn match_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut positional: Vec<ValueId> = Vec::new();
    let mut nomatch = r_core::object::NA_INTEGER;
    let mut incomparables_value: Option<ValueId> = None;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = roots.protect(force_if_promise(heap, interner, evaluated)?);
        // Delay materializing x and table until after the empty-input
        // check and the methods that may replace either object.
        let v = if tag_name
            .as_deref()
            .is_some_and(|tag| matches!(tag, "nomatch" | "incomparables"))
            || positional.len() >= 2
        {
            roots.protect(materialize_operand(heap, v)?)
        } else {
            v
        };
        match tag_name.as_deref() {
            Some("nomatch") => {
                nomatch = coercion::first_as_integer(heap, v);
            }
            Some("incomparables") => {
                incomparables_value = Some(v);
            }
            _ => positional.push(v),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if positional.len() < 2 {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    // GNU's positional order exactly — nomatch and incomparables ride
    // the third and fourth positions when untagged exactly as the formals
    // arrange.
    if positional.len() > 2 && nomatch == r_core::object::NA_INTEGER {
        nomatch = coercion::first_as_integer(heap, positional[2]);
    }
    if positional.len() > 3 && incomparables_value.is_none() {
        incomparables_value = Some(positional[3]);
    }
    // xtfrm and matching callbacks can hold unrooted transformed inputs.
    // Only forcing the explicitly rooted arguments is GC-transparent.
    let _opaque = heap.enter_opaque_primitive();
    let positions = match_operands(
        heap,
        interner,
        caller_env,
        positional[0],
        positional[1],
        nomatch,
        incomparables_value,
    )?;
    Ok(heap.alloc(RObject::Integer(positions)))
}

// unique.c::match_transform evaluates the generic in the .Internal
// caller's environment, independently of xtfrm ordering methods.
fn match_transform(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    value: ValueId,
) -> EvalResult {
    if get_attrib(heap, interner, value, "class").is_none() {
        return Ok(value);
    }
    if is_factor(heap, interner, value) {
        let roots = heap.eval.eval_roots.frame();
        let codes = roots.protect(materialize_operand(heap, value)?);
        return coercion::factor_labels(heap, interner, codes);
    }
    evaluation::eval_call_with_values(heap, interner, env, "mtfrm", &[value])
}

// GNU match5 handles empty inputs using their storage lengths before
// methods run. A transform may return a different number of match keys.
fn match_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    left: ValueId,
    right: ValueId,
    nomatch: i32,
    incomparables_value: Option<ValueId>,
) -> Result<Vec<i32>, RSignal> {
    for value in [left, right] {
        if value != ValueId::NIL
            && heap
                .object(value)
                .and_then(r_core::altrep::vector_len)
                .is_none()
            && get_attrib(heap, interner, value, "class").is_none()
        {
            return Err(EvalError::TypeError("'match' requires vector arguments").into());
        }
    }
    let len = vector_length(heap, left).unwrap_or(0);
    if len == 0 || vector_length(heap, right).unwrap_or(0) == 0 {
        heap.check_allocation(len, size_of::<i32>())?;
        return Ok(vec![nomatch; len]);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(left);
    roots.protect(right);
    if let Some(v) = incomparables_value {
        roots.protect(v);
    }
    let mut operands = [left, right];
    // For Date/character, parse and transform the character side first.
    // Comparing the decimal day count as text would match "17532" but
    // miss "2018-01-01". The format is fixed even for invalid inputs.
    let date_text = [1, 0].into_iter().find(|&i| {
        matches!(heap.object(operands[i]), Some(RObject::String(_)))
            && inherits_any_class(heap, interner, operands[1 - i], &["Date"])
    });
    if let Some(i) = date_text {
        let format =
            roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("%Y-%m-%d")])));
        operands[i] = roots.protect(evaluation::eval_call_with_values(
            heap,
            interner,
            caller_env,
            "as.Date.character",
            &[operands[i], format],
        )?);
    }
    let first = date_text.unwrap_or(0);
    for i in [first, 1 - first] {
        let key = roots.protect(match_transform(heap, interner, caller_env, operands[i])?);
        operands[i] = roots.protect(materialize_operand(heap, key)?);
    }
    let output_len = vector_length(heap, operands[0]).unwrap_or(0);
    heap.check_allocation(output_len, size_of::<i32>())?;
    // GNU match5 promotes lists and expressions to character along
    // with the other operand. Use the same conversion as as.character
    // so real/complex precision and the active print options agree.
    let character_family = operands.iter().any(|&v| {
        matches!(
            heap.object(v),
            Some(RObject::String(_) | RObject::List(_) | RObject::Expression(_))
        )
    });
    let mut incomparable = incomparables_value.filter(|&v| {
        v != ValueId::NIL
            && !matches!(
                heap.object(v), Some(RObject::Logical(values)) if values.as_slice() == [0]
            )
    });
    if character_family {
        for v in operands.iter_mut().chain(incomparable.iter_mut()) {
            if !matches!(heap.object(*v), Some(RObject::String(_))) {
                *v = roots.protect(coercion::coerce_character_storage(heap, interner, *v)?);
            }
        }
    }
    let [left, right] = operands;
    let incomparables = incomparable
        .map(|v| match_keys(heap, interner, v))
        .unwrap_or_default();
    Ok(match_positions(
        heap,
        interner,
        left,
        right,
        nomatch,
        &incomparables,
    ))
}

pub fn unique_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let value = operands[0];
    // Tagged walk: incomparables and fromLast.
    let mut from_last = false;
    let mut incomparables_na = false;
    let mut cursor = args;
    let mut positional_seen = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional_seen += 1;
        if positional_seen > 1 {
            let tag_name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            match tag_name.as_deref() {
                Some("fromLast") => {
                    if let Some(RObject::Logical(vals)) = heap.object(v) {
                        from_last = !vals.is_empty()
                            && vals[0] != 0
                            && vals[0] != r_core::object::NA_INTEGER;
                    }
                }
                Some("incomparables") => {
                    // NA in incomparables means NA values never compare.
                    incomparables_na = match heap.object(v) {
                        Some(RObject::Logical(vals)) => vals.contains(&r_core::object::NA_INTEGER),
                        Some(RObject::Real(vals)) => vals.iter().any(|x| x.is_nan()),
                        Some(RObject::String(vals)) => {
                            vals.iter().any(|x| interner.string_text(*x) == "\0NA")
                        }
                        _ => v != ValueId::NIL,
                    };
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }

    // GNU's unique.matrix/unique.array arrangement exactly as duplicated.R
    // arranges — unclassed dimmed input deduplicating along the first
    // margin, the surviving rows subset with drop = FALSE so dimensions
    // and the dimnames ride exactly as the matrix method arranges.
    if get_attrib(heap, interner, value, "class").is_none()
        && let Some(dimv) = get_attrib(heap, interner, value, "dim")
    {
        let dims: Vec<i32> = match heap.object(dimv) {
            Some(RObject::Integer(d)) => d.clone(),
            _ => Vec::new(),
        };
        if !dims.is_empty() && dims.iter().all(|&d| d >= 0) {
            let nrow = dims[0] as usize;
            let total: usize = dims.iter().map(|&d| d as usize).product();
            if nrow > 0 && total >= nrow && total.is_multiple_of(nrow) {
                let row_len = total / nrow;
                macro_rules! rowdedup {
                    ($variant:ident, $values:expr, $eq:expr) => {{
                        let values: &Vec<_> = $values;
                        if values.len() == total {
                            let eq = $eq;
                            let mut keep: Vec<usize> = Vec::new();
                            let order: Vec<usize> = if from_last {
                                (0..nrow).rev().collect()
                            } else {
                                (0..nrow).collect()
                            };
                            let mut representatives: Vec<usize> = Vec::new();
                            for &i in &order {
                                // Reverse iteration encounters last rows
                                // first exactly as duplicated's fromLast
                                // arranges — output ordering restoring the
                                // original positions either way.
                                let duplicate = representatives.iter().any(|&r| {
                                    (0..row_len)
                                        .all(|k| eq(&values[r + nrow * k], &values[i + nrow * k]))
                                });
                                if !duplicate {
                                    keep.push(i);
                                    representatives.push(i);
                                }
                            }
                            keep.sort_unstable();
                            let mut out: Vec<_> = Vec::with_capacity(keep.len() * row_len);
                            for k in 0..row_len {
                                for &i in &keep {
                                    out.push(values[i + nrow * k].clone());
                                }
                            }
                            let result = heap.alloc(RObject::$variant(out));
                            let mut newdims: Vec<i32> = vec![keep.len() as i32];
                            newdims.extend_from_slice(&dims[1..]);
                            let dim_obj = heap.alloc(RObject::Integer(newdims));
                            let mut result =
                                copy_with_attrib(heap, interner, result, "dim", dim_obj)
                                    .unwrap_or(result);
                            // GNU's dimnames rules exactly as the
                            // drop = FALSE subset arranges — the first
                            // margin's names thinning to the survivors,
                            // the remaining margins riding untouched.
                            if let Some(dnv) = get_attrib(heap, interner, value, "dimnames")
                                && let Some(RObject::List(parts)) = heap.object(dnv).cloned()
                                && !parts.is_empty()
                            {
                                let mut newparts: Vec<ValueId> = Vec::new();
                                let mut rownames_ok = true;
                                for (idx, part) in parts.iter().enumerate() {
                                    if idx == 0 && *part != ValueId::NIL {
                                        match heap.object(*part) {
                                            Some(RObject::String(rn)) => {
                                                let kept: Vec<_> = keep
                                                    .iter()
                                                    .filter(|&&i| i < rn.len())
                                                    .map(|&i| rn[i])
                                                    .collect();
                                                if kept.len() == keep.len() {
                                                    newparts
                                                        .push(heap.alloc(RObject::String(kept)));
                                                } else {
                                                    newparts.push(*part);
                                                }
                                            }
                                            _ => {
                                                rownames_ok = false;
                                                newparts.push(*part);
                                            }
                                        }
                                    } else {
                                        newparts.push(*part);
                                    }
                                }
                                let _ = rownames_ok;
                                let dn_obj = heap.alloc(RObject::List(newparts));
                                if let Ok(v) =
                                    copy_with_attrib(heap, interner, result, "dimnames", dn_obj)
                                {
                                    result = v;
                                }
                            }
                            return Ok(result);
                        }
                    }};
                }
                match heap.object(value) {
                    Some(RObject::Real(values)) => {
                        rowdedup!(Real, values, |a: &f64, b: &f64| {
                            if a.is_nan() && b.is_nan() {
                                a.to_bits() == b.to_bits()
                            } else {
                                a == b
                            }
                        });
                    }
                    Some(RObject::Integer(values)) => {
                        rowdedup!(Integer, values, |a: &i32, b: &i32| a == b);
                    }
                    Some(RObject::Logical(values)) => {
                        rowdedup!(Logical, values, |a: &i32, b: &i32| a == b);
                    }
                    Some(RObject::String(values)) => {
                        rowdedup!(
                            String,
                            values,
                            |a: &r_core::intern::InternedStr, b: &r_core::intern::InternedStr| a
                                == b
                        );
                    }
                    Some(RObject::List(values)) => {
                        rowdedup!(List, values, |a: &ValueId, b: &ValueId| {
                            structural_identical(heap, interner, *a, *b)
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    // Generic dedup over an indexable equality relation — keeps the first
    /// (or last, then re-ordered) occurrence per equivalence class.
    macro_rules! dedup {
        ($variant:ident, $values:expr, $is_na:expr, $eq:expr) => {{
            let values: &Vec<_> = $values;
            let is_na = $is_na;
            let eq = $eq;
            let n = values.len();
            let mut keep = vec![false; n];
            let order: Vec<usize> = if from_last {
                (0..n).rev().collect()
            } else {
                (0..n).collect()
            };
            let mut representatives: Vec<usize> = Vec::new();
            for &i in &order {
                let vi = &values[i];
                if is_na(vi) && incomparables_na {
                    keep[i] = true;
                    continue;
                }
                // Reverse iteration encounters last occurrences first, so
                // the plain keep-first-seen rule yields fromLast exactly —
                // output ordering restores original indices either way.
                let duplicate = representatives.iter().any(|&r| eq(&values[r], vi));
                if !duplicate {
                    keep[i] = true;
                    representatives.push(i);
                }
            }
            let out: Vec<_> = (0..n)
                .filter(|&i| keep[i])
                .map(|i| values[i].clone())
                .collect();
            // GNU's attribute rules exactly — class and levels riding
            // the deduplicated output exactly as unique arranges, names
            // and dimensional attributes never copying.
            let result = heap.alloc(RObject::$variant(out));
            let mut result = result;
            let attrib = heap
                .get(value)
                .map(|slot| slot.attrib)
                .unwrap_or(ValueId::NIL);
            let mut acursor = attrib;
            let mut aseen = std::collections::HashSet::new();
            while acursor != ValueId::NIL && aseen.insert(acursor) {
                // Extract before mutation — the attrib walk borrows
                // immutably while copy_with_attrib mutates.
                let parts = match heap.object(acursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
                    _ => None,
                };
                match parts {
                    Some((car, cdr, tag)) => {
                        let aname = match heap.object(tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                Some(interner.symbol_name(*name).to_string())
                            }
                            _ => None,
                        };
                        if let Some(aname) = aname {
                            if !matches!(aname.as_str(), "names" | "dim" | "dimnames") {
                                result = copy_with_attrib(heap, interner, result, &aname, car)
                                    .unwrap_or(result);
                            }
                        }
                        acursor = cdr;
                    }
                    None => break,
                }
            }
            return Ok(result);
        }};
    }

    match heap.object(value) {
        None | Some(RObject::Nil) => Ok(ValueId::NIL),
        Some(RObject::Real(values)) => {
            dedup!(Real, values, |v: &f64| v.is_nan(), |a: &f64, b: &f64| {
                // Bitwise equality: NaN payloads compare by bits so
                // canonical NaN and NA_real_ dedupe separately, and
                // NaN equals itself exactly as GNU's dedup requires.
                if a.is_nan() && b.is_nan() {
                    a.to_bits() == b.to_bits()
                } else {
                    a == b
                }
            });
        }
        Some(RObject::List(values)) => {
            dedup!(
                List,
                values,
                |_: &ValueId| false,
                |a: &ValueId, b: &ValueId| { structural_identical(heap, interner, *a, *b) }
            );
        }
        Some(RObject::Expression(values)) => {
            dedup!(
                Expression,
                values,
                |_: &ValueId| false,
                |a: &ValueId, b: &ValueId| { structural_identical(heap, interner, *a, *b) }
            );
        }
        Some(RObject::Integer(values)) => {
            dedup!(
                Integer,
                values,
                |v: &i32| *v == r_core::object::NA_INTEGER,
                |a: &i32, b: &i32| a == b
            );
        }
        Some(RObject::Logical(values)) => {
            dedup!(
                Logical,
                values,
                |v: &i32| *v == r_core::object::NA_INTEGER,
                |a: &i32, b: &i32| a == b
            );
        }
        Some(RObject::String(values)) => {
            dedup!(
                String,
                values,
                |v: &r_core::intern::InternedStr| interner.string_text(*v) == "\0NA",
                |a: &r_core::intern::InternedStr, b: &r_core::intern::InternedStr| a == b
            );
        }
        Some(RObject::Raw(values)) => {
            dedup!(Raw, values, |_: &u8| false, |a: &u8, b: &u8| a == b);
        }
        Some(RObject::Complex(values)) => {
            dedup!(
                Complex,
                values,
                |v: &r_core::object::RComplex| v.r.is_nan() || v.i.is_nan(),
                |a: &r_core::object::RComplex, b: &r_core::object::RComplex| {
                    let r_eq = if a.r.is_nan() && b.r.is_nan() {
                        a.r.to_bits() == b.r.to_bits()
                    } else {
                        a.r == b.r
                    };
                    let i_eq = if a.i.is_nan() && b.i.is_nan() {
                        a.i.to_bits() == b.i.to_bits()
                    } else {
                        a.i == b.i
                    };
                    r_eq && i_eq
                }
            );
        }
        _ => Err(EvalError::TypeError("unique requires an atomic vector").into()),
    }
}

/// pmatch(x, table, nomatch, duplicates.ok) — GNU's two-pass partial string
/// matching: exact matches consume table positions in x-order first, then
/// unique prefix matches claim the rest. Empty x strings never match at
/// all — not even the empty table entry — while NA matches NA exactly.
pub fn pmatch_primitive(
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
        &["x", "table", "nomatch", "duplicates.ok"],
    )?;
    let get = |i: usize| bound.get(i).copied().flatten();
    let positional: Vec<ValueId> = (0..4).filter_map(get).collect();
    let x_slot = bound[0];
    let table_slot = bound[1];
    let nomatch_slot = bound[2];
    let dup_slot = bound[3];
    let x_vals = match x_slot {
        Some(v) => strings_of_value(heap, interner, v).map_err(RSignal::from)?,
        None => return Err(EvalError::TypeError("pmatch requires x").into()),
    };
    let table_vals = match table_slot {
        Some(v) => strings_of_value(heap, interner, v).map_err(RSignal::from)?,
        None => return Err(EvalError::TypeError("pmatch requires table").into()),
    };
    let _ = positional;
    let nomatch: i32 = nomatch_slot
        .and_then(|v| first_real(heap, v).ok())
        .map(|v| v as i32)
        .unwrap_or(r_core::object::NA_INTEGER);
    let duplicates_ok = dup_slot
        .and_then(|v| logical_or_na(heap, v))
        .unwrap_or(false);
    let xs: Vec<String> = x_vals
        .iter()
        .map(|s| interner.utf8_text(*s).into_owned())
        .collect();
    let table: Vec<String> = table_vals
        .iter()
        .map(|s| interner.utf8_text(*s).into_owned())
        .collect();
    let mut used = vec![false; table.len()];
    let mut result = vec![nomatch; xs.len()];
    let mut unmatched: Vec<usize> = Vec::new();
    // Exact pass — NA matches NA, empty never matches.
    for (i, x) in xs.iter().enumerate() {
        if x.is_empty() {
            unmatched.push(i);
            continue;
        }
        let x_is_na = x == "NA" || x == "\0NA";
        let mut hit = None;
        for (j, entry) in table.iter().enumerate() {
            if used[j] && !duplicates_ok {
                continue;
            }
            let entry_is_na = entry == "NA" || entry == "\0NA";
            if x_is_na && entry_is_na {
                hit = Some(j);
                break;
            }
            if !x_is_na && !entry_is_na && x == entry {
                hit = Some(j);
                break;
            }
        }
        if let Some(j) = hit {
            result[i] = j as i32 + 1;
            used[j] = true;
        } else {
            unmatched.push(i);
        }
    }
    // Partial pass — unique non-empty prefix claims the position.
    for i in unmatched {
        let x = &xs[i];
        if x.is_empty() || x == "NA" || x == "\0NA" {
            continue;
        }
        let mut hits: Vec<usize> = Vec::new();
        for (j, entry) in table.iter().enumerate() {
            if used[j] && !duplicates_ok {
                continue;
            }
            if entry == "NA" || entry == "\0NA" {
                continue;
            }
            if entry.starts_with(x.as_str()) {
                hits.push(j);
            }
        }
        if hits.len() == 1 {
            result[i] = hits[0] as i32 + 1;
            used[hits[0]] = true;
        }
    }
    Ok(heap.alloc(RObject::Integer(result)))
}

/// Set-op flavor — the four GNU operations share the element pipeline.
pub enum SetOp {
    Union,
    Intersect,
    Diff,
    Equal,
}

/// Elements of a vector as comparable keys — strings verbatim with the NA
/// sentinel distinct, numerics by bits so NaN/NA dedupe exactly as GNU's
/// bitwise set membership, logicals/integer lifted through their values.
pub fn element_keys(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    match heap.object(value) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| format!("s:{}", interner.string_text(*v)))
            .collect(),
        Some(RObject::Real(vals)) => vals.iter().map(|v| format!("r:{}", v.to_bits())).collect(),
        Some(RObject::Integer(vals)) => vals.iter().map(|v| format!("i:{v}")).collect(),
        Some(RObject::Logical(vals)) => vals.iter().map(|v| format!("l:{v}")).collect(),
        _ => Vec::new(),
    }
}

/// union/intersect/setdiff/setequal — GNU's ordering contract exactly:
/// union takes x's unique values in x-order then y's not-yet-seen in
/// y-order; intersect and setdiff filter x's unique values in x-order;
/// setequal compares deduplicated membership both directions.
pub fn setop_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    op: SetOp,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x_keys = element_keys(heap, interner, operands[0]);
    let y_keys = element_keys(heap, interner, operands[1]);
    let dedup = |keys: &[String]| -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for k in keys {
            if !seen.contains(k) {
                seen.push(k.clone());
            }
        }
        seen
    };
    let xu = dedup(&x_keys);
    let yu = dedup(&y_keys);
    let result_keys: Vec<String> = match op {
        SetOp::Union => {
            let mut out = xu.clone();
            for k in &yu {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
            out
        }
        SetOp::Intersect => xu.iter().filter(|k| yu.contains(k)).cloned().collect(),
        SetOp::Diff => xu.iter().filter(|k| !yu.contains(k)).cloned().collect(),
        SetOp::Equal => {
            let xy = xu.iter().all(|k| yu.contains(k));
            let yx = yu.iter().all(|k| xu.contains(k));
            return Ok(heap.alloc(RObject::Logical(vec![(xy && yx) as i32])));
        }
    };
    // Rebuild in the dominant type — character when either side is
    // character, numeric otherwise, keys parsing back exactly.
    let stringly = matches!(heap.object(operands[0]), Some(RObject::String(_)))
        || matches!(heap.object(operands[1]), Some(RObject::String(_)));
    if stringly {
        let out: Vec<r_core::intern::InternedStr> = result_keys
            .iter()
            .map(|k| interner.intern_string(k.strip_prefix("s:").unwrap_or(k)))
            .collect();
        Ok(heap.alloc(RObject::String(out)))
    } else if matches!(
        heap.object(operands[0]),
        Some(RObject::Real(_)) | Some(RObject::Integer(_)) | Some(RObject::Logical(_))
    ) && matches!(
        heap.object(operands[1]),
        Some(RObject::Real(_)) | Some(RObject::Integer(_)) | Some(RObject::Logical(_))
    ) {
        let out: Vec<f64> = result_keys
            .iter()
            .filter_map(|k| {
                if let Some(bits) = k.strip_prefix("r:") {
                    bits.parse::<u64>().ok().map(f64::from_bits)
                } else if let Some(iv) = k.strip_prefix("i:") {
                    iv.parse::<i32>().ok().map(|v| {
                        if v == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v as f64
                        }
                    })
                } else if let Some(lv) = k.strip_prefix("l:") {
                    lv.parse::<i32>().ok().map(|v| v as f64)
                } else {
                    k.strip_prefix("s:").and_then(|s| s.parse::<f64>().ok())
                }
            })
            .collect();
        // Preserve integer type when both inputs are integer/logical —
        // exactly as GNU's type-faithful set ops.
        let both_int = matches!(
            heap.object(operands[0]),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        ) && matches!(
            heap.object(operands[1]),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        );
        if both_int {
            let ints: Vec<i32> = out
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *v as i32
                    }
                })
                .collect();
            return Ok(heap.alloc(RObject::Integer(ints)));
        }
        Ok(heap.alloc(RObject::Real(out)))
    } else {
        Ok(heap.alloc(RObject::Integer(Vec::new())))
    }
}

/// table(...) — count occurrences into GNU's classed frequency structure:
/// integer counts carrying dim, dimnames (named by the argument tag),
/// and class "table". Factors use level order, characters sort exactly
/// as GNU's factor coercion.
pub fn table_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The single-argument slice — multi-way tables are outside the
    // conformance surface. The dimension name comes from the tag exactly
    // as GNU's dnn default.
    let mut dim_name = String::new();
    let mut input = ValueId::NIL;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            dim_name = interner.symbol_name(*name).to_string();
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        input = force_if_promise(heap, interner, evaluated)?;
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Categories: factor levels in order when classed, sorted unique
    // otherwise — GNU's exactly. Factor values are integer codes needing
    // the level-label mapping; character vectors arrive verbatim.
    let factored = is_factor(heap, interner, input);
    let levels: Vec<String> = if factored {
        match get_attrib(heap, interner, input, "levels") {
            Some(levels_id) => string_vec(heap, interner, levels_id),
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    // GNU's input coercion exactly: numeric vectors pass through the
    // factor discipline — categories sorting numerically before their
    // character labelling — while character input sorts lexically.
    let numeric_input = matches!(
        heap.object(input),
        Some(RObject::Real(_)) | Some(RObject::Integer(_))
    ) && !factored;
    let values: Vec<String> = if factored {
        match heap.object(input) {
            Some(RObject::Integer(codes)) => codes
                .iter()
                .map(|c| {
                    if *c == r_core::object::NA_INTEGER || *c < 1 {
                        "\0NA".to_string()
                    } else {
                        levels
                            .get((*c as usize).saturating_sub(1))
                            .cloned()
                            .unwrap_or_default()
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    } else if numeric_input {
        match heap.object(input) {
            Some(RObject::Real(vals)) => vals
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        "\0NA".to_string()
                    } else {
                        r_core::print::format_real_scalar_d(*v, 15)
                    }
                })
                .collect(),
            Some(RObject::Integer(vals)) => vals
                .iter()
                .map(|v| {
                    if *v == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else {
                        v.to_string()
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    } else if matches!(heap.object(input), Some(RObject::Logical(_))) {
        match heap.object(input) {
            Some(RObject::Logical(vals)) => vals
                .iter()
                .map(|v| {
                    if *v == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else if *v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    } else {
        string_vec(heap, interner, input)
    };
    let categories: Vec<String> = if factored {
        levels.clone()
    } else if numeric_input {
        // Numeric sort before labelling exactly as GNU's factor levels —
        // 2 preceding 10 against the lexical order.
        let mut keyed: Vec<(f64, String)> = Vec::new();
        match heap.object(input) {
            Some(RObject::Real(vals)) => {
                for v in vals.iter() {
                    if !v.is_nan() {
                        keyed.push((*v, r_core::print::format_real_scalar_d(*v, 15)));
                    }
                }
            }
            Some(RObject::Integer(vals)) => {
                for v in vals.iter() {
                    if *v != r_core::object::NA_INTEGER {
                        keyed.push((*v as f64, v.to_string()));
                    }
                }
            }
            _ => {}
        }
        keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut cats: Vec<String> = keyed.into_iter().map(|(_, lab)| lab).collect();
        cats.dedup();
        cats
    } else {
        let mut cats: Vec<String> = values.iter().filter(|v| *v != "\0NA").cloned().collect();
        cats.sort();
        cats.dedup();
        cats
    };
    let counts: Vec<i32> = categories
        .iter()
        .map(|cat| values.iter().filter(|v| *v == cat).count() as i32)
        .collect();
    let mut result = heap.alloc(RObject::Integer(counts));
    // Structure: dim, dimnames with the tag-derived dimension name, class —
    // names() reading through the one-dimensional dimnames fallback exactly
    // as GNU's attrib discipline rather than a materialized attribute.
    let dim_obj = heap.alloc(RObject::Integer(vec![categories.len() as i32]));
    result = copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)?;
    let cat_obj = heap.alloc(RObject::String(
        categories
            .iter()
            .map(|c| interner.intern_string(c))
            .collect(),
    ));
    let dimnames_list = heap.alloc(RObject::List(vec![cat_obj]));
    let dnn = heap.alloc(RObject::String(vec![interner.intern_string(&dim_name)]));
    let dimnames_list =
        copy_with_attrib(heap, interner, dimnames_list, "names", dnn).map_err(RSignal::from)?;
    result = copy_with_attrib(heap, interner, result, "dimnames", dimnames_list)
        .map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("table")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

/// `match.arg` — GNU's argument resolution exactly: a length-one input
/// expands against the choices through exact-then-unique-prefix, the
/// failure raising the signature error.
pub fn matcharg_primitive(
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
        &["arg", "choices", "several.ok"],
    )?;
    let mut choices: Vec<String> = match bound[1] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    // GNU's formals derivation exactly: choices absent reads the calling
    // closure's formal default for the argument — eval(formals(sys.function(
    // sys.parent()))[[name]]) — the innermost context carrying the closure.
    if bound[1].is_none() {
        let raw = raw_args(heap, args);
        let param_name = raw
            .first()
            .and_then(|e| match heap.object(*e) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "arg".to_string());
        // GNU's sys.function(sys.parent()) exactly: the closure whose body
        // invoked match.arg — the context frame identical to the caller
        // environment the primitive was invoked with, never an unrelated
        // frame riding further out.
        if let Some(ctx) = heap
            .eval
            .contexts
            .iter()
            .rev()
            .find(|ctx| ctx.frame == caller_env)
        {
            let closure = ctx.closure;
            let frame = ctx.frame;
            if closure != ValueId::NIL
                && let Some(RObject::Closure { formals, .. }) = heap.object(closure).cloned()
            {
                let mut cursor = formals;
                let mut seen = std::collections::HashSet::new();
                while cursor != ValueId::NIL && seen.insert(cursor) {
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, tag }) => {
                            let tag_text = match heap.object(*tag) {
                                Some(RObject::Symbol { name, .. }) => {
                                    interner.symbol_name(*name).to_string()
                                }
                                _ => String::new(),
                            };
                            if tag_text == param_name && *car != ValueId::MISSING {
                                let default_val = eval(heap, interner, *car, frame)?;
                                let default_val = force_if_promise(heap, interner, default_val)?;
                                if let Some(RObject::String(vals)) = heap.object(default_val) {
                                    choices = vals
                                        .iter()
                                        .map(|s| interner.string_text(*s).to_string())
                                        .collect();
                                }
                                break;
                            }
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
            }
        }
    }
    let inputs: Vec<String> = match bound[0] {
        Some(v) => {
            // GNU's type gate precedes every matching branch exactly:
            // only NULL (the first-choice arrangement) or an actual
            // character vector enters pmatch — numeric input never
            // coerces through as.character here.
            if !matches!(
                heap.object(v),
                Some(RObject::Nil) | Some(RObject::String(_))
            ) {
                return Err(EvalError::Condition(
                    "'arg' must be NULL or a character vector".to_string(),
                )
                .into());
            }
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    // GNU's identical-input resolution exactly: the argument matching
    // the choices wholesale — the missing-argument default path — answers
    // the first choice.
    if inputs.len() == choices.len()
        && inputs.iter().zip(choices.iter()).all(|(a, b)| a == b)
        && !inputs.is_empty()
    {
        let out = interner.intern_string(&inputs[0]);
        return Ok(heap.alloc(RObject::String(vec![out])));
    }
    // NULL input answers the first choice exactly as GNU.
    if inputs.is_empty() && !choices.is_empty() {
        let out = interner.intern_string(&choices[0]);
        return Ok(heap.alloc(RObject::String(vec![out])));
    }
    if inputs.len() == 1 {
        let input = &inputs[0];
        if let Some(pos) = choices.iter().position(|c| c == input) {
            let out = interner.intern_string(&choices[pos]);
            return Ok(heap.alloc(RObject::String(vec![out])));
        }
        let prefixes: Vec<&String> = choices
            .iter()
            .filter(|c| c.starts_with(input.as_str()) && !input.is_empty())
            .collect();
        if prefixes.len() == 1 {
            let out = interner.intern_string(prefixes[0]);
            return Ok(heap.alloc(RObject::String(vec![out])));
        }
        let rendered = choices
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let msg = if choices.len() == 1 {
            format!("'arg' should be {rendered}")
        } else {
            format!("'arg' should be one of {rendered}")
        };
        return Err(EvalError::Condition(msg).into());
    }
    // Vector input answers elementwise expansion exactly as the several.ok
    // reading arranges.
    let out: Vec<r_core::intern::InternedStr> = inputs
        .iter()
        .map(|i| interner.intern_string(&char_expand_impl(i, &choices, "\0NA")))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn duplicated_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // fromLast scans backward; incomparables values never count as
    // duplicated — NA itself comparable unless excluded. The scan
    // order decides which twin is flagged: the FIRST occurrence
    // in scan order is canonical, later ones duplicate.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut positional: Vec<ValueId> = Vec::new();
    let mut from_last = false;
    let mut incomparables_value: Option<ValueId> = None;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = roots.protect(eval(heap, interner, car, caller_env)?);
        let v = roots.protect(force_if_promise(heap, interner, vpre)?);
        match tname.as_deref() {
            Some("fromLast") => from_last = logical_scalar(heap, v),
            Some("incomparables") => {
                // FALSE is the empty incomparables case; every other
                // atomic value participates through match() equality.
                if !matches!(heap.object(v), Some(RObject::Logical(l)) if l.as_slice() == [0]) {
                    incomparables_value = Some(v);
                }
            }
            _ => positional.push(v),
        }
        cursor = next;
    }
    if positional.is_empty() {
        return Err(EvalError::TypeError("duplicated requires a vector").into());
    }
    if positional[0] == ValueId::NIL {
        return if id == DUPLICATED {
            Ok(heap.alloc(RObject::Logical(Vec::new())))
        } else {
            Ok(heap.alloc(RObject::Integer(vec![0])))
        };
    }
    if incomparables_value.is_none()
        && let Some(value) = positional.get(1).copied()
        && !matches!(heap.object(value), Some(RObject::Logical(l)) if l.as_slice() == [0])
    {
        incomparables_value = Some(value);
    }
    if let Some(RObject::List(values) | RObject::Expression(values)) = heap.object(positional[0]) {
        let mut duplicated = vec![0; values.len()];
        let forward = 0..values.len();
        let mut order: Box<dyn Iterator<Item = usize>> = if from_last {
            Box::new(forward.rev())
        } else {
            Box::new(forward)
        };
        let mut seen = Vec::new();
        for index in &mut order {
            let value = values[index];
            if seen
                .iter()
                .any(|&previous| structural_identical(heap, interner, previous, value))
            {
                if id != DUPLICATED {
                    return Ok(heap.alloc(RObject::Integer(vec![(index + 1) as i32])));
                }
                duplicated[index] = 1;
            } else {
                seen.push(value);
            }
        }
        return if id == DUPLICATED {
            Ok(heap.alloc(RObject::Logical(duplicated)))
        } else {
            Ok(heap.alloc(RObject::Integer(vec![0])))
        };
    }
    // Use the same atomic equality as match and unique. In particular,
    // signed zeros compare equal and NA is distinct from ordinary NaN.
    if incomparables_value.is_none()
        && let Some(RObject::Altrep(provider)) = heap.object(positional[0])
        && let Some(_seq) = provider.compact_integer_sequence()
    {
        return if id == DUPLICATED {
            let n = provider.len();
            heap.check_allocation(n, size_of::<i32>())?;
            Ok(heap.alloc(RObject::Logical(vec![0; n])))
        } else {
            Ok(heap.alloc(RObject::Integer(vec![0])))
        };
    }
    let value = roots.protect(materialize_operand(heap, positional[0])?);
    if incomparables_value.is_none()
        && let Some(RObject::Integer(values) | RObject::Logical(values)) = heap.object(value)
    {
        let n = values.len();
        let mut seen = std::collections::HashSet::<i32>::with_capacity(n.min(4096));
        let mut dup = if id == DUPLICATED {
            vec![0i32; n]
        } else {
            Vec::new()
        };
        for offset in 0..n {
            let i = if from_last { n - 1 - offset } else { offset };
            if !seen.insert(values[i]) {
                if id != DUPLICATED {
                    return Ok(heap.alloc(RObject::Integer(vec![(i + 1) as i32])));
                }
                dup[i] = 1;
            }
        }
        return Ok(heap.alloc(if id == DUPLICATED {
            RObject::Logical(dup)
        } else {
            RObject::Integer(vec![0])
        }));
    }
    let vals = match_keys(heap, interner, value);
    // GNU unique.c coerces exclusions to the type of x before comparison.
    // In particular, logical NA must exclude NA_character_ but not "NA".
    let mut incomparable_keys = std::collections::HashSet::new();
    if let Some(v) = incomparables_value
        && vector_length(heap, v).is_some_and(|n| n > 0)
    {
        let v = roots.protect(materialize_operand(heap, v)?);
        let converted = match (heap.object(value), heap.object(v)) {
            (Some(x), Some(y)) if std::mem::discriminant(x) == std::mem::discriminant(y) => v,
            (Some(RObject::String(_)), _) => coercion::coerce_character_storage(heap, interner, v)?,
            (Some(RObject::Logical(_)), _) => coercion::coerce_logical(heap, interner, v)?,
            (Some(RObject::Integer(_)), _) => {
                coercion::coerce_integer_at(heap, interner, v, caller_env, None)?
            }
            (Some(RObject::Real(_)), _) => {
                coercion::coerce_double(heap, interner, v, Some(caller_env))?
            }
            (Some(RObject::Complex(_)), _) => {
                coercion::coerce_complex(heap, interner, v, caller_env)?
            }
            (Some(RObject::Raw(_)), _) => coercion::coerce_raw(heap, interner, v, caller_env)?,
            _ => v,
        };
        incomparable_keys.extend(match_keys(heap, interner, converted));
    }
    let n = vals.len();
    let mut seen = std::collections::HashSet::new();
    let mut dup = if id == DUPLICATED {
        vec![0i32; n]
    } else {
        Vec::new()
    };
    for offset in 0..n {
        let i = if from_last { n - 1 - offset } else { offset };
        let key = vals[i].as_str();
        if !incomparable_keys.contains(key) && !seen.insert(key) {
            if id != DUPLICATED {
                return Ok(heap.alloc(RObject::Integer(vec![(i + 1) as i32])));
            }
            dup[i] = 1;
        }
    }
    Ok(heap.alloc(if id == DUPLICATED {
        RObject::Logical(dup)
    } else {
        RObject::Integer(vec![0])
    }))
}
