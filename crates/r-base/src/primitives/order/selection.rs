//! Selection, quantification, NA-action, interval lookup, and sortedness primitives.

use super::super::*;

/// `which(x)` — 1-based positions of TRUE entries, GNU exactly; NA
/// positions drop out.
/// GNU do_which: TRUE positions of a logical vector, carrying the
/// matching subset of its names.
pub fn which_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let Some(RObject::Logical(values)) = heap.object(value) else {
        return Err(EvalError::Condition("argument to 'which' is not logical".to_string()).into());
    };
    let positions: Vec<i32> = values
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v == 1).then_some((i + 1) as i32))
        .collect();
    let names = match get_attrib(heap, interner, value, "names") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(names)) => Some(
                values
                    .iter()
                    .zip(names)
                    .filter_map(|(&v, &name)| (v == 1).then_some(name))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        },
        None => None,
    };
    let result = heap.alloc(RObject::Integer(positions));
    match names {
        Some(names) => {
            let names = heap.alloc(RObject::String(names));
            copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
        }
        None => Ok(result),
    }
}

/// `any(x)`/`all(x)` — GNU's quantifier NA semantics: any is TRUE if any
/// entry is TRUE, NA if none TRUE but some NA, FALSE otherwise; all
/// mirrors.
pub fn quantifier_primitive(heap: &mut Heap, op: PrimitiveId, value: ValueId) -> EvalResult {
    let values = logicals_of_value(heap, value).map_err(RSignal::from)?;
    let na = r_core::object::NA_INTEGER;
    let trues = values.iter().filter(|v| **v != 0 && **v != na).count();
    let falses = values.iter().filter(|v| **v == 0).count();
    let nas = values.len() - trues - falses;
    let result = if op == ANY {
        if trues > 0 {
            1
        } else if nas > 0 {
            na
        } else {
            0
        }
    } else if falses > 0 {
        0
    } else if nas > 0 {
        na
    } else {
        1
    };
    Ok(heap.alloc(RObject::Logical(vec![result])))
}

/// `ifelse(test, yes, no)` — GNU's vectorized conditional: elementwise
/// selection with yes/no recycling. The slice covers numeric both-sides;
/// NA test positions yield NA.
pub fn ifelse_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let tests = logicals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    // GNU: a zero-length test selects nothing, and the result is logical
    // empty regardless of the branch types.
    if tests.is_empty() {
        return Ok(heap.alloc(RObject::Logical(vec![])));
    }
    let na_int = r_core::object::NA_INTEGER;
    let yes_is_str = matches!(heap.object(operands[1]), Some(RObject::String(_)));
    let no_is_str = matches!(heap.object(operands[2]), Some(RObject::String(_)));
    // GNU promotes to the common type of the branches — character wins,
    // then real, then integer — and NA tests yield the type's NA.
    if yes_is_str || no_is_str {
        let yes_id = coerce_character(heap, interner, operands[1])?;
        let yes = string_vec(heap, interner, yes_id);
        let no_id = coerce_character(heap, interner, operands[2])?;
        let no = string_vec(heap, interner, no_id);
        let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(tests.len());
        for (i, test) in tests.iter().enumerate() {
            let chosen = if *test == na_int {
                "\0NA".to_string()
            } else if *test != 0 {
                if yes.is_empty() {
                    "\0NA".to_string()
                } else {
                    yes[i % yes.len()].clone()
                }
            } else if no.is_empty() {
                "\0NA".to_string()
            } else {
                no[i % no.len()].clone()
            };
            out.push(interner.intern_string(&chosen));
        }
        return Ok(heap.alloc(RObject::String(out)));
    }
    // GNU's type hierarchy: the result takes the common type of the branches
    // — logical+logical stays logical, integer mixtures stay integer, any
    // real input widens to double exactly as the coercion hierarchy.
    let rank = |v: ValueId| -> u32 {
        match heap.object(v) {
            Some(RObject::Logical(_)) => 0,
            Some(RObject::Integer(_)) => 1,
            Some(RObject::Complex(_)) => 3,
            _ => 2,
        }
    };
    let result_rank = rank(operands[1]).max(rank(operands[2]));
    // Complex branches select elementwise exactly as the numeric path —
    // the highest rank in the coercion hierarchy.
    if result_rank == 3 {
        let as_complex = |heap: &Heap, v: ValueId| -> Vec<r_core::object::RComplex> {
            match heap.object(v) {
                Some(RObject::Complex(vals)) => vals.clone(),
                _ => numerics_of(heap, v)
                    .unwrap_or_default()
                    .iter()
                    .map(|&r| r_core::object::RComplex { r, i: 0.0 })
                    .collect(),
            }
        };
        let yes = as_complex(heap, operands[1]);
        let no = as_complex(heap, operands[2]);
        let na_z = r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: 0.0,
        };
        let mut out: Vec<r_core::object::RComplex> = Vec::with_capacity(tests.len());
        for (i, test) in tests.iter().enumerate() {
            if *test == na_int {
                out.push(na_z);
            } else if *test != 0 {
                out.push(if yes.is_empty() {
                    na_z
                } else {
                    yes[i % yes.len()]
                });
            } else {
                out.push(if no.is_empty() {
                    na_z
                } else {
                    no[i % no.len()]
                });
            }
        }
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    let yes = numerics_of(heap, operands[1]).map_err(RSignal::from)?;
    let no = numerics_of(heap, operands[2]).map_err(RSignal::from)?;
    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
    let mut out = Vec::with_capacity(tests.len());
    for (i, test) in tests.iter().enumerate() {
        if *test == na_int {
            out.push(na_real);
        } else if *test != 0 {
            out.push(if yes.is_empty() {
                na_real
            } else {
                yes[i % yes.len()]
            });
        } else {
            out.push(if no.is_empty() {
                na_real
            } else {
                no[i % no.len()]
            });
        }
    }
    match result_rank {
        0 => Ok(heap.alloc(RObject::Logical(
            out.iter()
                .map(|&v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        v as i32
                    }
                })
                .collect(),
        ))),
        1 => Ok(heap.alloc(RObject::Integer(
            out.iter()
                .map(|&v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        v as i32
                    }
                })
                .collect(),
        ))),
        _ => Ok(heap.alloc(RObject::Real(out))),
    }
}

/// na.omit / na.exclude — drop missing entries and record their positions
/// in the na.action attribute exactly as GNU: indices named after the
/// dropped elements, classed "omit" or "exclude".
pub fn na_action_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    which: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let value = operands[0];

    // Elementwise missingness across the atomic shapes the cases pin.
    enum Item {
        Real(f64),
        Int(i32),
        Logical(i32),
        Text(String),
    }
    let (items, template): (Vec<Item>, u8) = match heap.object(value) {
        Some(RObject::Real(vals)) => (vals.iter().map(|v| Item::Real(*v)).collect(), 0),
        Some(RObject::Integer(vals)) => (vals.iter().map(|v| Item::Int(*v)).collect(), 1),
        Some(RObject::Logical(vals)) => (vals.iter().map(|v| Item::Logical(*v)).collect(), 2),
        Some(RObject::String(vals)) => (
            vals.iter()
                .map(|v| Item::Text(interner.string_text(*v).to_string()))
                .collect(),
            3,
        ),
        _ => (Vec::new(), 1),
    };
    let is_na = |item: &Item| -> bool {
        match item {
            Item::Real(v) => v.is_nan(),
            Item::Int(v) => *v == r_core::object::NA_INTEGER,
            Item::Logical(v) => *v == r_core::object::NA_INTEGER,
            Item::Text(s) => s == "\0NA",
        }
    };
    let names: Vec<String> = match get_attrib(heap, interner, value, "names") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };

    let mut kept_indices: Vec<usize> = Vec::new();
    let mut dropped: Vec<usize> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if is_na(item) {
            dropped.push(i);
        } else {
            kept_indices.push(i);
        }
    }

    let kept_real: Vec<f64> = kept_indices
        .iter()
        .filter_map(|&i| match &items[i] {
            Item::Real(v) => Some(*v),
            Item::Int(v) => Some(*v as f64),
            Item::Logical(v) => Some(*v as f64),
            _ => None,
        })
        .collect();
    let mut result = match template {
        0 => heap.alloc(RObject::Real(kept_real)),
        1 => heap.alloc(RObject::Integer(
            kept_indices
                .iter()
                .filter_map(|&i| match &items[i] {
                    Item::Int(v) => Some(*v),
                    _ => None,
                })
                .collect(),
        )),
        2 => heap.alloc(RObject::Logical(
            kept_indices
                .iter()
                .filter_map(|&i| match &items[i] {
                    Item::Logical(v) => Some(*v),
                    Item::Int(v) => Some(*v),
                    _ => None,
                })
                .collect(),
        )),
        3 => {
            let interned: Vec<r_core::intern::InternedStr> = kept_indices
                .iter()
                .filter_map(|&i| match &items[i] {
                    Item::Text(s) => Some(interner.intern_string(s)),
                    _ => None,
                })
                .collect();
            heap.alloc(RObject::String(interned))
        }
        _ => unreachable!(),
    };

    // Kept names survive on the result exactly as GNU preserves them.
    if !names.is_empty() {
        let kept_names: Vec<r_core::intern::InternedStr> = kept_indices
            .iter()
            .map(|&i| interner.intern_string(names.get(i).map(|s| s.as_str()).unwrap_or("")))
            .collect();
        let names_obj = heap.alloc(RObject::String(kept_names));
        result =
            copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)?;
    }

    if !dropped.is_empty() {
        let mut action = heap.alloc(RObject::Integer(
            dropped.iter().map(|i| *i as i32 + 1).collect(),
        ));
        if !names.is_empty() {
            let dropped_names: Vec<r_core::intern::InternedStr> = dropped
                .iter()
                .map(|&i| interner.intern_string(names.get(i).map(|s| s.as_str()).unwrap_or("")))
                .collect();
            let names_obj = heap.alloc(RObject::String(dropped_names));
            action = copy_with_attrib(heap, interner, action, "names", names_obj)
                .map_err(RSignal::from)?;
        }
        let class_name = if which == NA_OMIT { "omit" } else { "exclude" };
        let class_obj = heap.alloc(RObject::String(vec![interner.intern_string(class_name)]));
        action =
            copy_with_attrib(heap, interner, action, "class", class_obj).map_err(RSignal::from)?;
        result =
            copy_with_attrib(heap, interner, result, "na.action", action).map_err(RSignal::from)?;
    }
    Ok(result)
}

/// findInterval(x, vec) — GNU's binary-search classification exactly:
/// for each x the index of the largest vec element not exceeding it,
/// zero when x precedes the first break.
pub fn find_interval_primitive(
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
        &["x", "vec", "rightmost.closed", "all.inside", "left.open"],
    )?;
    let numbers = |slot: Option<ValueId>| {
        use std::borrow::Cow;
        match slot.and_then(|v| heap.object(v)) {
            Some(RObject::Real(values)) => Cow::Borrowed(values.as_slice()),
            _ => Cow::Owned(
                slot.and_then(|v| reals_of_value(heap, v).ok())
                    .unwrap_or_default(),
            ),
        }
    };
    let xs = numbers(slots[0]);
    let breaks = numbers(slots[1]);
    let flag = |slot: Option<ValueId>| -> bool {
        slot.and_then(|v| match heap.object(v) {
            Some(RObject::Logical(vals)) => vals
                .first()
                .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
            _ => None,
        })
        .unwrap_or(false)
    };
    let rightmost_closed = flag(slots[2]);
    let all_inside = flag(slots[3]);
    let left_open = flag(slots[4]);
    // GNU's findInterval2 exactly as appl/interv.c: the boundary macros
    // answer before any interval search — rightmost_closed under
    // left_open closes the *leftmost* interval instead, and all_inside
    // coerces every outside answer into 1 or n-1. The interior count
    // reads as the largest index the bisection's equality direction
    // arranges — xt[i] <= x counting left-inclusive, xt[i] < x left-open.
    // The public contract requires sorted breaks. Keep the original scan
    // for unchecked, unordered inputs rather than bisecting invalid data.
    let sorted = breaks.windows(2).all(|w| w[0] <= w[1]);
    let n = breaks.len();
    // Ascending queries can share a cursor for a linear merge. For short
    // batches a binary search avoids traversing a much longer break vector.
    let ascending = sorted && xs.len() >= n && xs.windows(2).all(|w| w[0] <= w[1]);
    let mut cursor = 0;
    let out: Vec<i32> = xs
        .iter()
        .map(|x| {
            if x.is_nan() {
                return r_core::object::NA_INTEGER;
            }
            if n == 0 {
                return 0;
            }
            let x_grtr = |v: f64| *x > v || (!left_open && *x >= v);
            let x_smlr = |v: f64| *x < v || (left_open && *x <= v);
            if x_grtr(breaks[n - 1]) {
                return if all_inside || (rightmost_closed && *x == breaks[n - 1]) {
                    (n as i32) - 1
                } else {
                    n as i32
                };
            }
            if x_smlr(breaks[0]) {
                return if all_inside || (rightmost_closed && *x == breaks[0]) {
                    1
                } else {
                    0
                };
            }
            if ascending {
                while cursor < n && x_grtr(breaks[cursor]) {
                    cursor += 1;
                }
                return cursor as i32;
            }
            if !sorted {
                return breaks.iter().take_while(|&&b| x_grtr(b)).count() as i32;
            }
            if left_open {
                breaks.partition_point(|b| *b < *x) as i32
            } else {
                breaks.partition_point(|b| *b <= *x) as i32
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

pub(in crate::primitives) fn is_unsorted_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU sortedness across the atomic types: numeric, character,
    // complex (real then imaginary), and raw each order by their
    // own keys; NA participation makes the result NA unless na.rm
    // drops it; strictly counts equality as unsorted.
    let mut xval = ValueId::NIL;
    let mut na_rm = false;
    let mut strictly = false;
    let mut cursor = args;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("na.rm") => na_rm = logical_scalar(heap, value),
            Some("strictly") => strictly = logical_scalar(heap, value),
            _ => {
                if xval == ValueId::NIL {
                    xval = value;
                }
            }
        }
        cursor = next;
    }
    // GNU do_isunsorted: non-atomic objects (such as data.frame) with
    // length >= 2 fall through to base::.gtn(x, strictly).
    if matches!(heap.object(xval), Some(RObject::List(items)) if items.len() >= 2)
        && r_core::attrib::get_attrib(heap, interner, xval, "class").is_some()
    {
        let gtn_sym = interner.intern_symbol(".gtn");
        if let Some(base_ns) = heap.packages.base_namespace_id
            && let Some(binding) = r_core::env::lookup_in_frame(heap, base_ns, gtn_sym)
        {
            let roots = heap.eval.eval_roots.frame();
            let fun = roots.protect(binding.value);
            let x_root = roots.protect(xval);
            let strictly_val =
                roots.protect(heap.alloc(RObject::Logical(vec![i32::from(strictly)])));
            let tail = roots.protect(heap.alloc(RObject::Pairlist {
                car: strictly_val,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }));
            let arg_list = roots.protect(heap.alloc(RObject::Pairlist {
                car: x_root,
                cdr: tail,
                tag: ValueId::NIL,
            }));
            let call = roots.protect(heap.alloc(RObject::Language {
                car: fun,
                cdr: arg_list,
                tag: ValueId::NIL,
            }));
            return eval(heap, interner, call, caller_env);
        }
    }
    // Keys as (primary, secondary, is_na) triples — complex ordering
    // uses both parts, everything else keys on the primary alone.
    let keys: Vec<(f64, f64, bool)> = match heap.object(xval) {
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|v| (*v, 0.0, v.to_bits() == r_core::object::NA_REAL_BITS))
            .collect(),
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    (0.0, 0.0, true)
                } else {
                    (v as f64, 0.0, false)
                }
            })
            .collect(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|z| {
                let na = z.r.to_bits() == r_core::object::NA_REAL_BITS
                    || z.i.to_bits() == r_core::object::NA_REAL_BITS
                    || z.r.is_nan()
                    || z.i.is_nan();
                (z.r, z.i, na)
            })
            .collect(),
        Some(RObject::Raw(vals)) => vals.iter().map(|&v| (v as f64, 0.0, false)).collect(),
        Some(RObject::String(vals)) => {
            // Character ordering is lexicographic in the C locale —
            // encode strings as rank positions of their sorted order.
            let texts: Vec<(String, bool)> = vals
                .iter()
                .map(|v| {
                    let tx = interner.string_text(*v).to_string();
                    (tx.clone(), tx == "\0NA")
                })
                .collect();
            let mut order: Vec<String> = texts
                .iter()
                .filter(|(_, na)| !na)
                .map(|(s, _)| s.clone())
                .collect();
            order.sort();
            order.dedup();
            texts
                .iter()
                .map(|(s, na)| {
                    if *na {
                        (0.0, 0.0, true)
                    } else {
                        let rank = order.iter().position(|o| o == s).unwrap_or(0) as f64;
                        (rank, 0.0, false)
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    };
    // The base wrapper decides length-one sortedness before NA
    // propagation, and an NA in a longer vector dominates the answer
    // unless na.rm removes it. In particular NA trumps even a detected
    // descent: is.unsorted(c(2, 1, NA)) is NA, not TRUE.
    if keys.len() < 2 {
        return Ok(heap.alloc(RObject::Logical(vec![0])));
    }
    let had_na = keys.iter().any(|(_, _, na)| *na);
    if had_na && !na_rm {
        return Ok(heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER])));
    }
    let filtered: Vec<(f64, f64)> = keys
        .iter()
        .filter(|(_, _, na)| !*na)
        .map(|(a, b, _)| (*a, *b))
        .collect();
    let mut result = 0i32;
    for w in filtered.windows(2) {
        let descending = w[0].0 > w[1].0 || (w[0].0 == w[1].0 && w[0].1 > w[1].1);
        let equal = w[0].0 == w[1].0 && w[0].1 == w[1].1;
        if descending || (strictly && equal) {
            result = 1;
            break;
        }
    }
    Ok(heap.alloc(RObject::Logical(vec![result])))
}
