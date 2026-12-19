//! R-level `order` and `rank` primitives.

use super::super::*;
use super::keys::{OrderKey, collect_order_args, compare_keys, flag_lookup, order_keys};

/// order(x, ..., na.last=TRUE, decreasing=FALSE) — the stable 1-based
/// permutation exactly as GNU's radix order: na.last=TRUE sorts missing
/// last, FALSE first, NA removes them from the result entirely.
pub fn order_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (positional, named) = collect_order_args(heap, interner, args, caller_env)?;
    let x = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("order requires an argument"))?;
    let keys = order_keys(heap, interner, x);
    let na_last = flag_lookup(heap, &positional, &named, "na.last", usize::MAX)
        .map(|v| logical_or_na(heap, v))
        .unwrap_or(Some(true));
    let decreasing = flag_lookup(heap, &positional, &named, "decreasing", usize::MAX)
        .map(|v| logical_or_na(heap, v).unwrap_or(false))
        .unwrap_or(false);

    let mut indices: Vec<usize> = (0..keys.len()).collect();
    indices.sort_by(|&a, &b| {
        use std::cmp::Ordering;
        let ka = &keys[a];
        let kb = &keys[b];
        let a_na = matches!(ka, OrderKey::Na);
        let b_na = matches!(kb, OrderKey::Na);
        let ordering = match (a_na, b_na) {
            (true, true) => Ordering::Equal,
            (true, false) => {
                return if na_last == Some(false) {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            (false, true) => {
                return if na_last == Some(false) {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
            (false, false) => compare_keys(&heap.io.locale_collate, ka, kb),
        };
        if decreasing {
            ordering.reverse()
        } else {
            ordering
        }
    });
    let out: Vec<i32> = indices
        .iter()
        .filter(|&&i| !(na_last.is_none() && matches!(keys[i], OrderKey::Na)))
        .map(|i| *i as i32 + 1)
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

/// rank(x, na.last=TRUE, ties.method="average") — GNU's exact matrix:
/// missing entries join the ranking with sequential integer positions
/// before (na.last=FALSE) or after (TRUE) the ranked values, or drop out
/// entirely (na.last=NA); ties resolve average/first/last/min/max.
pub fn rank_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (positional, named) = collect_order_args(heap, interner, args, caller_env)?;
    let x = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("rank requires an argument"))?;
    let keys = order_keys(heap, interner, x);
    // GNU's na.last rules exactly: the string "keep" alone keeps
    // missing entries as NA in place; logical NA removes them outright;
    // TRUE sorts them last and FALSE first.
    #[derive(PartialEq)]
    enum NaLast {
        Remove,
        First,
        Last,
        Keep,
    }
    let na_last = match flag_lookup(heap, &positional, &named, "na.last", 1) {
        None => NaLast::Last,
        Some(v) => {
            let logical_na = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first() == Some(&r_core::object::NA_INTEGER));
            if logical_na {
                NaLast::Remove
            } else if let Some(text) = string_operand(heap, interner, v) {
                if text == "keep" {
                    NaLast::Keep
                } else {
                    match logical_or_na(heap, v) {
                        None => NaLast::Remove,
                        Some(false) => NaLast::First,
                        Some(true) => NaLast::Last,
                    }
                }
            } else {
                match logical_or_na(heap, v) {
                    None => NaLast::Remove,
                    Some(false) => NaLast::First,
                    Some(true) => NaLast::Last,
                }
            }
        }
    };
    let ties_method = flag_lookup(heap, &positional, &named, "ties.method", 2)
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "average".to_string());

    let na_count = keys.iter().filter(|k| matches!(k, OrderKey::Na)).count();
    let non_na: Vec<usize> = (0..keys.len())
        .filter(|&i| !matches!(keys[i], OrderKey::Na))
        .collect();
    let mut sorted = non_na.clone();
    let collate = heap.io.locale_collate.clone();
    sorted.sort_by(|&a, &b| compare_keys(&collate, &keys[a], &keys[b]));

    // The shift applied to non-missing ranks when missing values sort first.
    let shift = if na_last == NaLast::First {
        na_count as f64
    } else {
        0.0
    };
    let mut ranks: Vec<Option<f64>> = vec![None; keys.len()];
    let mut cursor = 0usize;
    while cursor < sorted.len() {
        let mut end = cursor + 1;
        while end < sorted.len()
            && compare_keys(&collate, &keys[sorted[cursor]], &keys[sorted[end]])
                == std::cmp::Ordering::Equal
        {
            end += 1;
        }
        let first_rank = cursor as f64 + 1.0 + shift;
        let last_rank = end as f64 + shift;
        for (tie_position, slot) in (cursor..end).enumerate() {
            let rank = match ties_method.as_str() {
                "first" => first_rank + tie_position as f64,
                "last" => last_rank - tie_position as f64,
                "min" => first_rank,
                "max" => last_rank,
                _ => (first_rank + last_rank) / 2.0,
            };
            ranks[sorted[slot]] = Some(rank);
        }
        cursor = end;
    }

    // Missing entries: sequential positions at the edge they sort toward,
    // in original order exactly as GNU — never tie-averaged — while the
    // "keep" option leaves them missing in place.
    if na_last == NaLast::First || na_last == NaLast::Last {
        let mut next = if na_last == NaLast::First {
            1.0
        } else {
            non_na.len() as f64 + 1.0
        };
        for (i, key) in keys.iter().enumerate() {
            if matches!(key, OrderKey::Na) {
                ranks[i] = Some(next);
                next += 1.0;
            }
        }
    }

    let present: Vec<f64> = ranks.iter().filter_map(|r| *r).collect();
    let any_fractional = present.iter().any(|v| v.fract() != 0.0);
    if na_last == NaLast::Remove {
        if any_fractional {
            return Ok(heap.alloc(RObject::Real(present)));
        }
        return Ok(heap.alloc(RObject::Integer(
            present.iter().map(|v| *v as i32).collect(),
        )));
    }
    // NA entries encode through the type's own missing sentinel exactly
    // as GNU — NA_integer_ in the integral answer, NaN in the real.
    if any_fractional {
        let all: Vec<f64> = ranks.iter().map(|r| r.unwrap_or(f64::NAN)).collect();
        return Ok(heap.alloc(RObject::Real(all)));
    }
    let all: Vec<i32> = ranks
        .iter()
        .map(|r| match r {
            Some(v) => *v as i32,
            None => r_core::object::NA_INTEGER,
        })
        .collect();
    Ok(heap.alloc(RObject::Integer(all)))
}
