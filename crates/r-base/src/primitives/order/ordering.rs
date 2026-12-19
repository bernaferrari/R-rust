//! R-level ordering, transformation, and list-sorting primitives: `sort`/`rev`/`unique`, `xtfrm`,
//! and `sort.list`.

use super::super::*;

/// `sort`/`rev`/`unique` — ordering and deduplication over atomic vectors.
/// GNU's sort drops NAs by default (na.last=NA); the slice follows that.
pub fn ordering_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let value = operands[0];
    // rev is generic reversal exactly as GNU — any vector or list
    // reverses elementwise with names carried along; only sort continues
    // into the ordering machinery below.
    if op == REV {
        let reversed = reverse_value(heap, interner, value)?;
        // GNU's attribute rules exactly — class and levels riding the
        // reversed output exactly as rev arranges, names and dimensional
        // attributes never copying.
        let mut result = reversed;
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
                    if let Some(aname) = aname
                        && !matches!(aname.as_str(), "names" | "dim" | "dimnames")
                    {
                        result =
                            copy_with_attrib(heap, interner, result, &aname, car).unwrap_or(result);
                    }
                    acursor = cdr;
                }
                None => break,
            }
        }
        return Ok(result);
    }
    // Tagged-argument walk: decreasing and na.last arrive tagged or
    // positional exactly as GNU's argument matching.
    let mut decreasing = false;
    // na.last tri-state: None = remove (GNU default NA), Some(true) = end,
    // Some(false) = front.
    let mut na_last: Option<bool> = None;
    let mut positional_seen = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional_seen += 1;
        if positional_seen == 1 {
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
            continue;
        }
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        let truthy = |id: ValueId| -> Option<bool> {
            match heap.object(id) {
                Some(RObject::Logical(vals)) if !vals.is_empty() => {
                    if vals[0] == r_core::object::NA_INTEGER {
                        None
                    } else {
                        Some(vals[0] != 0)
                    }
                }
                _ => None,
            }
        };
        let is_na_value = matches!(
            heap.object(v),
            Some(RObject::Logical(vals)) if !vals.is_empty() && vals[0] == r_core::object::NA_INTEGER
        );
        match tag_name.as_deref() {
            Some("decreasing") => decreasing = truthy(v).unwrap_or(false),
            Some("na.last") => {
                na_last = if is_na_value {
                    None
                } else {
                    match truthy(v) {
                        Some(true) => Some(true),
                        _ => Some(false),
                    }
                };
            }
            _ => {
                if positional_seen == 2 {
                    decreasing = truthy(v).unwrap_or(false);
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    macro_rules! per_type {
        ($variant:ident, $ord:expr, $na:expr) => {
            match heap.object(value) {
                Some(RObject::$variant(values)) => {
                    let mut out = values.clone();
                    match op {
                        SORT => {
                            let na_count = out.iter().filter(|v| $ord(**v)).count();
                            out.retain(|v| !$ord(*v));
                            out.sort_by(|a, b| {
                                a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                            });
                            if decreasing {
                                out.reverse();
                            }
                            // GNU na.last: absent/NA drops (already done);
                            // TRUE appends after the final order, FALSE
                            // prepends — placement ignores decreasing.
                            match na_last {
                                Some(true) => {
                                    for _ in 0..na_count {
                                        out.push($na);
                                    }
                                }
                                Some(false) => {
                                    for _ in 0..na_count {
                                        out.insert(0, $na);
                                    }
                                }
                                None => {}
                            }
                        }
                        REV => out.reverse(),
                        _ => {
                            let mut seen: Vec<_> = Vec::new();
                            out.retain(|v| {
                                if seen.iter().any(|s| s == v) {
                                    false
                                } else {
                                    seen.push(*v);
                                    true
                                }
                            });
                        }
                    }
                    // GNU's attribute rules exactly — class and levels
                    // riding the ordered output exactly as sort and rev
                    // arrange, names and dimensional attributes never copying.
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
                                        result =
                                            copy_with_attrib(heap, interner, result, &aname, car)
                                                .unwrap_or(result);
                                    }
                                }
                                acursor = cdr;
                            }
                            None => break,
                        }
                    }
                    return Ok(result);
                }
                _ => {}
            }
        };
    }
    let is_na_int = |v: i32| v == r_core::object::NA_INTEGER;
    let is_na_real = |v: f64| v.is_nan();
    per_type!(Integer, is_na_int, r_core::object::NA_INTEGER);
    per_type!(
        Real,
        is_na_real,
        f64::from_bits(r_core::object::NA_REAL_BITS)
    );
    per_type!(Logical, is_na_int, r_core::object::NA_INTEGER);
    // Character vectors order lexicographically — GNU's C-locale byte order
    // for the slice; the NA sentinel text sorts out exactly as numeric NA.
    if let Some(RObject::String(values)) = heap.object(value) {
        let mut out: Vec<String> = values
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect();
        match op {
            SORT => {
                let na_count = out.iter().filter(|v| *v == "\0NA").count();
                out.retain(|v| v != "\0NA");
                out.sort();
                if decreasing {
                    out.reverse();
                }
                match na_last {
                    Some(true) => {
                        for _ in 0..na_count {
                            out.push("\0NA".to_string());
                        }
                    }
                    Some(false) => {
                        for _ in 0..na_count {
                            out.insert(0, "\0NA".to_string());
                        }
                    }
                    None => {}
                }
            }
            REV => out.reverse(),
            _ => {
                let mut seen: Vec<String> = Vec::new();
                out.retain(|v| {
                    if seen.contains(v) {
                        false
                    } else {
                        seen.push(v.clone());
                        true
                    }
                });
            }
        }
        let interned: Vec<r_core::intern::InternedStr> =
            out.iter().map(|s| interner.intern_string(s)).collect();
        return Ok(heap.alloc(RObject::String(interned)));
    }
    Err(EvalError::TypeError("ordering requires a numeric vector").into())
}

/// xtfrm — the ordering surrogate: numeric input passes through, character
/// input ranks into integer positions exactly as GNU's sort permutation.
pub fn xtfrm_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Use the regular primitive dispatch frame: xtfrm.AsIs removes
    // its own class and forwards to the next method with NextMethod().
    let probe =
        dispatch::probe_primitive_methods(heap, interner, "xtfrm", args, caller_env, Some(XTFRM))?;
    if let Some(result) = probe.dispatched {
        return Ok(result);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(probe.promised_args);
    let x = roots.protect(probe.object);
    let sym = interner.intern_symbol("xtfrm.default");
    if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
        let method = force_if_promise(heap, interner, binding.value)?;
        if matches!(heap.object(method), Some(RObject::Closure { .. })) {
            return s3_apply_args(heap, interner, method, probe.promised_args, caller_env);
        }
    }
    match heap.object(x) {
        Some(RObject::Real(vals)) => {
            // The payload returns unclassed exactly as GNU — xtfrm strips
            // the object's class into plain numeric ordering keys.
            let fresh: Vec<f64> = vals.clone();
            Ok(heap.alloc(RObject::Real(fresh)))
        }
        Some(RObject::Integer(vals)) => {
            let fresh: Vec<i32> = vals.clone();
            Ok(heap.alloc(RObject::Integer(fresh)))
        }
        Some(RObject::Logical(vals)) => {
            let fresh: Vec<i32> = vals.clone();
            Ok(heap.alloc(RObject::Logical(fresh)))
        }
        Some(RObject::String(vals)) => {
            let texts: Vec<String> = vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect();
            let mut order: Vec<usize> = (0..texts.len()).collect();
            let collate = heap.io.locale_collate.clone();
            order.sort_by(|&a, &b| {
                r_core::locale::scollate_cmp_text(&collate, &texts[a], &texts[b])
            });
            let mut ranks = vec![0i32; texts.len()];
            let mut rank = 0i32;
            for (pos, &idx) in order.iter().enumerate() {
                if pos > 0 && texts[idx] != texts[order[pos - 1]] {
                    rank += 1;
                }
                ranks[idx] = rank + 1;
            }
            Ok(heap.alloc(RObject::Integer(ranks)))
        }
        _ => Err(EvalError::TypeError("xtfrm requires an atomic vector").into()),
    }
}

/// sort.list — ordering indices with GNU's na.last semantics: TRUE appends
/// NA positions, FALSE fronts them, NA drops them entirely.
pub fn sort_list_primitive(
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
        &["x", "partial", "na.last", "decreasing", "method"],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError("sort.list requires x"))
        .map_err(RSignal::from)?;
    let na_last = bound[2].map(|v| logical_or_na(heap, v));
    let decreasing = bound[3]
        .and_then(|v| logical_or_na(heap, v))
        .unwrap_or(false);
    enum Key {
        Real(f64),
        Text(String),
        Logical(i32),
    }
    let mut keys: Vec<Option<Key>> = Vec::new();
    match heap.object(x) {
        Some(RObject::Real(vals)) => {
            for v in vals.iter() {
                keys.push(if v.is_nan() {
                    None
                } else {
                    Some(Key::Real(*v))
                });
            }
        }
        Some(RObject::Integer(vals)) => {
            for v in vals.iter() {
                keys.push(if *v == r_core::object::NA_INTEGER {
                    None
                } else {
                    Some(Key::Real(*v as f64))
                });
            }
        }
        Some(RObject::Logical(vals)) => {
            for v in vals.iter() {
                keys.push(if *v == r_core::object::NA_INTEGER {
                    None
                } else {
                    Some(Key::Logical(*v))
                });
            }
        }
        Some(RObject::String(vals)) => {
            for v in vals.iter() {
                let text = interner.string_text(*v);
                keys.push(if text == "\0NA" {
                    None
                } else {
                    Some(Key::Text(text.to_string()))
                });
            }
        }
        _ => return Err(EvalError::TypeError("sort.list requires an atomic vector").into()),
    }
    let mut present: Vec<usize> = keys
        .iter()
        .enumerate()
        .filter(|(_, k)| k.is_some())
        .map(|(i, _)| i)
        .collect();
    present.sort_by(|&a, &b| {
        let ord = match (&keys[a], &keys[b]) {
            (Some(Key::Real(x)), Some(Key::Real(y))) => {
                x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
            }
            (Some(Key::Text(x)), Some(Key::Text(y))) => {
                r_core::locale::scollate_cmp_text(&heap.io.locale_collate, x, y)
            }
            (Some(Key::Logical(x)), Some(Key::Logical(y))) => x.cmp(y),
            _ => std::cmp::Ordering::Equal,
        };
        if decreasing { ord.reverse() } else { ord }
    });
    let absent: Vec<usize> = keys
        .iter()
        .enumerate()
        .filter(|(_, k)| k.is_none())
        .map(|(i, _)| i)
        .collect();
    let drop_nas = matches!(na_last, Some(None));
    if drop_nas {
        // GNU's na.last = NA compacts before ordering: the returned indices
        // address the NA-stripped vector, not the original positions.
        let mut compact_positions: Vec<usize> = Vec::new();
        let mut compact_index: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            if k.is_some() {
                compact_index.insert(i, compact_positions.len());
                compact_positions.push(i);
            }
        }
        let mut compacted: Vec<usize> = compact_positions.clone();
        compacted.sort_by(|&a, &b| {
            let ord = match (&keys[a], &keys[b]) {
                (Some(Key::Real(x)), Some(Key::Real(y))) => {
                    x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
                }
                (Some(Key::Text(x)), Some(Key::Text(y))) => {
                    r_core::locale::scollate_cmp_text(&heap.io.locale_collate, x, y)
                }
                (Some(Key::Logical(x)), Some(Key::Logical(y))) => x.cmp(y),
                _ => std::cmp::Ordering::Equal,
            };
            if decreasing { ord.reverse() } else { ord }
        });
        let out: Vec<i32> = compacted
            .iter()
            .map(|orig| compact_index[orig] as i32 + 1)
            .collect();
        return Ok(heap.alloc(RObject::Integer(out)));
    }
    let mut ordering: Vec<usize> = Vec::new();
    if matches!(na_last, Some(Some(false))) {
        ordering.extend(absent.iter().copied());
    }
    ordering.extend(present.iter().copied());
    if !matches!(na_last, Some(Some(false))) {
        ordering.extend(absent.iter().copied());
    }
    let out: Vec<i32> = ordering.iter().map(|i| *i as i32 + 1).collect();
    Ok(heap.alloc(RObject::Integer(out)))
}
