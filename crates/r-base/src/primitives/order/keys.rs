//! Shared sort scalars, atomic comparison helpers, multi-key ordering, and argument collection.

use super::super::*;

#[derive(Clone)]
pub(super) enum SortScalar {
    Int(i32),
    Real(f64),
    Complex(f64, f64),
    Text(String),
}

pub(super) fn sort_scalars(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
) -> Option<Vec<SortScalar>> {
    match heap.object(x) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            Some(vals.iter().map(|v| SortScalar::Int(*v)).collect())
        }
        Some(RObject::Real(vals)) => Some(vals.iter().map(|v| SortScalar::Real(*v)).collect()),
        Some(RObject::Complex(vals)) => {
            Some(vals.iter().map(|v| SortScalar::Complex(v.r, v.i)).collect())
        }
        Some(RObject::String(vals)) => Some(
            vals.iter()
                .map(|v| SortScalar::Text(interner.string_text(*v).to_string()))
                .collect(),
        ),
        _ => None,
    }
}

fn sort_scalar_missing(value: &SortScalar) -> bool {
    match value {
        SortScalar::Int(v) => *v == r_core::object::NA_INTEGER,
        SortScalar::Real(v) => v.is_nan(),
        SortScalar::Complex(r, i) => r.is_nan() || i.is_nan(),
        SortScalar::Text(v) => v == "\0NA",
    }
}

pub(super) fn compare_sort_scalars(
    collate: &str,
    a: &SortScalar,
    b: &SortScalar,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let am = sort_scalar_missing(a);
    let bm = sort_scalar_missing(b);
    match (am, bm) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    match (a, b) {
        (SortScalar::Int(x), SortScalar::Int(y)) => x.cmp(y),
        (SortScalar::Real(x), SortScalar::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (SortScalar::Complex(xr, xi), SortScalar::Complex(yr, yi)) => xr
            .partial_cmp(yr)
            .unwrap_or(Ordering::Equal)
            .then_with(|| xi.partial_cmp(yi).unwrap_or(Ordering::Equal)),
        (SortScalar::Text(x), SortScalar::Text(y)) => {
            r_core::locale::scollate_cmp_text(collate, x, y)
        }
        _ => Ordering::Equal,
    }
}

pub(super) fn rebuild_sort_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    values: &[SortScalar],
) -> Result<ValueId, EvalError> {
    Ok(match heap.object(source) {
        Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(
            values
                .iter()
                .map(|v| match v {
                    SortScalar::Int(x) => *x,
                    _ => 0,
                })
                .collect(),
        )),
        Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(
            values
                .iter()
                .map(|v| match v {
                    SortScalar::Int(x) => *x,
                    _ => 0,
                })
                .collect(),
        )),
        Some(RObject::Real(_)) => heap.alloc(RObject::Real(
            values
                .iter()
                .map(|v| match v {
                    SortScalar::Real(x) => *x,
                    _ => f64::NAN,
                })
                .collect(),
        )),
        Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(
            values
                .iter()
                .map(|v| match v {
                    SortScalar::Complex(r, i) => r_core::object::RComplex { r: *r, i: *i },
                    _ => r_core::object::RComplex {
                        r: f64::NAN,
                        i: f64::NAN,
                    },
                })
                .collect(),
        )),
        Some(RObject::String(_)) => heap.alloc(RObject::String(
            values
                .iter()
                .map(|v| match v {
                    SortScalar::Text(x) => interner.intern_string(x),
                    _ => interner.intern_string("\0NA"),
                })
                .collect(),
        )),
        _ => {
            return Err(EvalError::Condition(
                "only atomic vectors can be sorted".to_string(),
            ));
        }
    })
}

pub(super) fn atomic_is_missing(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
    index: usize,
) -> bool {
    match heap.object(x) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            vals.get(index).copied() == Some(r_core::object::NA_INTEGER)
        }
        Some(RObject::Real(vals)) => vals.get(index).is_some_and(|v| v.is_nan()),
        Some(RObject::Complex(vals)) => vals
            .get(index)
            .is_some_and(|v| v.r.is_nan() || v.i.is_nan()),
        Some(RObject::String(vals)) => vals
            .get(index)
            .is_some_and(|v| interner.string_text(*v) == "\0NA"),
        _ => false,
    }
}

pub(super) fn atomic_compare_elements(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
    a: usize,
    b: usize,
) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    match heap.object(x) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            Some(vals.get(a)?.cmp(vals.get(b)?))
        }
        Some(RObject::Real(vals)) => Some(
            vals.get(a)?
                .partial_cmp(vals.get(b)?)
                .unwrap_or(Ordering::Equal),
        ),
        Some(RObject::Complex(vals)) => {
            let x = vals.get(a)?;
            let y = vals.get(b)?;
            Some(
                x.r.partial_cmp(&y.r)
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| x.i.partial_cmp(&y.i).unwrap_or(Ordering::Equal)),
            )
        }
        Some(RObject::String(vals)) => {
            let x = interner.string_text(*vals.get(a)?);
            let y = interner.string_text(*vals.get(b)?);
            // GNU's ordering rules resolve strings through Scollate —
            // unsigned byte order in the C/POSIX locale, the alphabetic
            // collation in UTF-8 locale families.
            Some(r_core::locale::scollate_cmp_bytes(
                &heap.io.locale_collate,
                x.as_bytes(),
                y.as_bytes(),
            ))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum StringOrder {
    Locale,
    Radix,
    Appearance,
}

/// Stable multi-key ordering shared by GNU's order and radixsort internal
/// entries. Missing placement is controlled by na.last before the key-wise
/// decreasing reversal; ties retain original position exactly as R's
/// index-tiebreaking shell/radix arrangements answer.
pub(super) fn unsupported_comparison(heap: &Heap, key: ValueId) -> Option<&'static str> {
    match heap.object(key) {
        Some(RObject::List(_)) => Some("list"),
        Some(RObject::Expression(_)) => Some("expression"),
        Some(RObject::Raw(_)) => Some("raw"),
        _ => None,
    }
}

pub(super) fn comparison_error(kind: &str, routine: &str) -> EvalError {
    EvalError::Condition(format!("unimplemented type '{kind}' in '{routine}'\n"))
}

pub(super) fn sortable(heap: &Heap, x: ValueId) -> bool {
    matches!(
        heap.object(x),
        Some(
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
        )
    )
}

// The missing-value bucket is independent of direction. Flipping the sign
// bit for positive doubles and all bits for negative doubles gives unsigned
// keys in numeric order, with space at both ends for missing values.
pub(super) fn numeric_order(
    heap: &Heap,
    x: ValueId,
    decreasing: bool,
    na_last: Option<bool>,
) -> Option<Vec<usize>> {
    let missing = if na_last == Some(false) { 0 } else { u64::MAX };
    let direction = if decreasing { u64::MAX } else { 0 };
    let object = heap.object(x)?;
    // For doubles with a shared power-of-two grid, low fraction bytes
    // carry no ordering information. The sign transform turns zero into
    // 0xff for negatives, but sign and higher bytes already distinguish
    // those keys. Keep at least the top 16 bits so even infinities remain
    // distinct from both missing buckets. No rounding of inputs.
    let skip = match object {
        RObject::Real(values) if values.len() >= 1024 => {
            let bits = values.iter().fold(0u64, |bits, x| bits | x.to_bits());
            (bits.trailing_zeros() as usize / 8).min(6)
        }
        _ => 0,
    };
    let keys: Vec<u64> = match object {
        RObject::Real(values) => values
            .iter()
            .map(|&v| {
                if v.is_nan() {
                    return missing;
                }
                let bits = if v == 0.0 { 0 } else { v.to_bits() };
                let sign = 1 << 63;
                direction ^ if bits & sign == 0 { bits ^ sign } else { !bits }
            })
            .collect(),
        RObject::Integer(values) | RObject::Logical(values) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    missing
                } else {
                    direction ^ u64::from(v as u32 ^ (1 << 31))
                }
            })
            .collect(),
        _ => return None,
    };
    let mut indices: Vec<_> = (0..keys.len())
        .filter(|&i| na_last.is_some() || keys[i] != missing)
        .collect();
    if indices.len() < 1024 {
        indices.sort_by_key(|&i| keys[i]);
        return Some(indices);
    }
    // Stable least-significant-byte passes keep the original order of ties,
    // including mixed NA/NaN. Skip uniform bytes (common for integers).
    // Every pass has the same multiset of keys. Build all histograms
    // before permuting the indices to avoid repeated random gathers.
    let mut histograms = [[0usize; 256]; 8];
    for &i in &indices {
        for (counts, byte) in histograms.iter_mut().zip(keys[i].to_le_bytes()) {
            counts[byte as usize] += 1;
        }
    }
    let mut scratch = vec![0; indices.len()];
    for (pass, offsets) in histograms.iter_mut().enumerate().skip(skip) {
        let bucket = |i: usize| ((keys[i] >> (8 * pass)) & 255) as usize;
        if offsets[bucket(indices[0])] == indices.len() {
            continue;
        }
        let mut start = 0;
        for offset in offsets.iter_mut() {
            let count = *offset;
            *offset = start;
            start += count;
        }
        for &i in &indices {
            let offset = &mut offsets[bucket(i)];
            scratch[*offset] = i;
            *offset += 1;
        }
        std::mem::swap(&mut indices, &mut scratch);
    }
    Some(indices)
}

pub(super) fn stable_multi_order(
    heap: &Heap,
    interner: &SymbolInterner,
    keys: &[ValueId],
    decreasing: &[bool],
    na_last: Option<bool>,
    strings: StringOrder,
) -> Result<Vec<usize>, EvalError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    if let [key] = keys
        && let Some(indices) = numeric_order(
            heap,
            *key,
            decreasing.first().copied().unwrap_or(false),
            na_last,
        )
    {
        return Ok(indices);
    }
    let n = vector_length(heap, keys[0]).unwrap_or(0);
    let mut appearance_ranks: Vec<Option<Vec<usize>>> = Vec::with_capacity(keys.len());
    for key in keys {
        if !matches!(strings, StringOrder::Appearance)
            || !matches!(heap.object(*key), Some(RObject::String(_)))
        {
            appearance_ranks.push(None);
            continue;
        }
        let mut first_seen = std::collections::HashMap::<String, usize>::new();
        let mut ranks = vec![0usize; n];
        if let Some(RObject::String(vals)) = heap.object(*key) {
            for (i, value) in vals.iter().enumerate() {
                let text = interner.string_text(*value).to_string();
                let next = first_seen.len();
                ranks[i] = *first_seen.entry(text).or_insert(next);
            }
        }
        appearance_ranks.push(Some(ranks));
    }
    let mut row_missing = vec![false; n];
    for key in keys {
        for (i, missing) in row_missing.iter_mut().enumerate() {
            *missing |= atomic_is_missing(heap, interner, *key, i);
        }
    }
    let mut indices: Vec<usize> = (0..n).collect();
    // A secondary key is compared only to break ties. Unsupported keys
    // are harmless for an empty or singleton input, or after unique keys.
    let mut unsupported = None;
    indices.sort_by(|&a, &b| {
        use std::cmp::Ordering;
        for (col, key) in keys.iter().enumerate() {
            if let Some(kind) = unsupported_comparison(heap, *key) {
                unsupported.get_or_insert(kind);
                return a.cmp(&b);
            }
            let am = atomic_is_missing(heap, interner, *key, a);
            let bm = atomic_is_missing(heap, interner, *key, b);
            let ord = match (am, bm) {
                (true, true) => Ordering::Equal,
                (true, false) => {
                    if na_last == Some(false) {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    }
                }
                (false, true) => {
                    if na_last == Some(false) {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                }
                (false, false) => {
                    let plain =
                        if let Some(ranks) = appearance_ranks.get(col).and_then(|v| v.as_ref()) {
                            ranks[a].cmp(&ranks[b])
                        } else if matches!(strings, StringOrder::Radix)
                            && let Some(RObject::String(values)) = heap.object(*key)
                        {
                            interner
                                .string_bytes(values[a])
                                .cmp(interner.string_bytes(values[b]))
                        } else {
                            atomic_compare_elements(heap, interner, *key, a, b)
                                .unwrap_or(Ordering::Equal)
                        };
                    if decreasing.get(col).copied().unwrap_or(false)
                        && appearance_ranks.get(col).and_then(|v| v.as_ref()).is_none()
                    {
                        plain.reverse()
                    } else {
                        plain
                    }
                }
            };
            if ord != Ordering::Equal {
                return ord;
            }
        }
        a.cmp(&b)
    });
    if let Some(kind) = unsupported {
        let routine = if keys.len() == 1 {
            "orderVector1"
        } else {
            "listgreater"
        };
        return Err(comparison_error(kind, routine));
    }
    if na_last.is_none() {
        indices.retain(|i| !row_missing[*i]);
    }
    Ok(indices)
}

pub(super) fn permute_atomic_value(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    x: ValueId,
    indices: &[usize],
) -> Result<ValueId, EvalError> {
    Ok(match heap.object(x) {
        Some(RObject::Logical(vals)) => {
            heap.alloc(RObject::Logical(indices.iter().map(|i| vals[*i]).collect()))
        }
        Some(RObject::Integer(vals)) => {
            heap.alloc(RObject::Integer(indices.iter().map(|i| vals[*i]).collect()))
        }
        Some(RObject::Real(vals)) => {
            heap.alloc(RObject::Real(indices.iter().map(|i| vals[*i]).collect()))
        }
        Some(RObject::Complex(vals)) => {
            heap.alloc(RObject::Complex(indices.iter().map(|i| vals[*i]).collect()))
        }
        Some(RObject::String(vals)) => {
            heap.alloc(RObject::String(indices.iter().map(|i| vals[*i]).collect()))
        }
        _ => {
            return Err(EvalError::Condition(
                "only atomic vectors can be sorted".to_string(),
            ));
        }
    })
}

/// Keys for ordering — numeric and character vectors both participate
/// exactly as GNU's radix order admits them.
pub enum OrderKey {
    Real(f64),
    Text(String),
    Na,
}

pub fn order_keys(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<OrderKey> {
    match heap.object(value) {
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|v| {
                if v.is_nan() {
                    OrderKey::Na
                } else {
                    OrderKey::Real(*v)
                }
            })
            .collect(),
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    OrderKey::Na
                } else {
                    OrderKey::Real(*v as f64)
                }
            })
            .collect(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| {
                let text = interner.string_text(*v).to_string();
                if text == "\0NA" {
                    OrderKey::Na
                } else {
                    OrderKey::Text(text)
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn compare_keys(collate: &str, a: &OrderKey, b: &OrderKey) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (OrderKey::Real(x), OrderKey::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        // GNU's ordering rules resolve strings through Scollate.
        (OrderKey::Text(x), OrderKey::Text(y)) => r_core::locale::scollate_cmp_text(collate, x, y),
        _ => Ordering::Equal,
    }
}

/// Positional+named argument collection shared by order/rank — first
/// argument positional, flags resolved by tag with positional fallback.
pub fn collect_order_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<BinArgs, RSignal> {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok((positional, named))
}

pub fn flag_lookup(
    heap: &Heap,
    positional: &[ValueId],
    named: &[(String, ValueId)],
    name: &str,
    position: usize,
) -> Option<ValueId> {
    named
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| *v)
        .or_else(|| positional.get(position).copied())
        .filter(|_v| {
            let _ = heap;
            true
        })
}
