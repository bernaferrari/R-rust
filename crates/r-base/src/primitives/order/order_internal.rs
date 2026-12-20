//! Internal multi-key ordering and ranking primitives: `order`, `radixsort`, and `rank`.

use super::super::*;
use super::keys::{
    StringOrder, atomic_compare_elements, atomic_is_missing, comparison_error, numeric_order,
    sortable, stable_multi_order, unsupported_comparison,
};

/// GNU's order(na.last, decreasing, ...) internal entry: positional flags
/// followed by any number of equal-length vector keys.
pub fn order_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() < 2 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    let na_last = logical_or_na(heap, operands[0]);
    if na_last.is_none() {
        return Err(EvalError::Condition("invalid 'na.last' value".to_string()).into());
    }
    let decreasing = logical_or_na(heap, operands[1]);
    if decreasing.is_none() {
        return Err(EvalError::Condition("'decreasing' must be TRUE or FALSE".to_string()).into());
    }
    if operands.len() == 2 {
        return Ok(ValueId::NIL);
    }
    let keys = &operands[2..];
    let mut n: Option<usize> = None;
    for (pos, key) in keys.iter().enumerate() {
        let Some(len) = vector_length(heap, *key) else {
            return Err(
                EvalError::Condition(format!("argument {} is not a vector", pos + 1)).into(),
            );
        };
        if unsupported_comparison(heap, *key).is_none() && !sortable(heap, *key) {
            return Err(
                EvalError::Condition(format!("argument {} is not a vector", pos + 1)).into(),
            );
        }
        match n {
            None => n = Some(len),
            Some(prev) if prev != len => {
                return Err(EvalError::Condition("argument lengths differ".to_string()).into());
            }
            _ => {}
        }
    }
    let decreasing = decreasing == Some(true);
    let decreasing = vec![decreasing; keys.len()];
    let indices = stable_multi_order(
        heap,
        interner,
        keys,
        &decreasing,
        na_last,
        StringOrder::Locale,
    )
    .map_err(RSignal::from)?;
    Ok(heap.alloc(RObject::Integer(
        indices.iter().map(|i| *i as i32 + 1).collect(),
    )))
}

/// GNU's radixsort(na.last, decreasing, group, sortStr, ...) internal
/// entry. The implementation uses stable lexicographic key ordering rather
/// than radix passes, preserving the observable permutation and grouping
/// contract without arithmetic reordering.
pub fn radixsort_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() < 4 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    let na_mode = match heap.object(operands[0]) {
        Some(RObject::Logical(vals))
            if vals.first().copied() == Some(r_core::object::NA_INTEGER) =>
        {
            None
        }
        _ => Some(logical_or_na(heap, operands[0]) == Some(true)),
    };
    let group = logical_or_na(heap, operands[2]) == Some(true);
    let sort_str = logical_or_na(heap, operands[3]) == Some(true);
    if operands.len() == 4 {
        return Ok(ValueId::NIL);
    }
    let keys = &operands[4..];
    let decreasing_len = vector_length(heap, operands[1]).unwrap_or(0);
    if decreasing_len != keys.len() {
        return Err(EvalError::Condition(
            "length(decreasing) must match the number of order arguments".to_string(),
        )
        .into());
    }
    let mut decreasing = Vec::with_capacity(keys.len());
    if let Some(RObject::Logical(vals)) = heap.object(operands[1]) {
        for value in vals {
            if *value == r_core::object::NA_INTEGER {
                return Err(EvalError::Condition(
                    "'decreasing' elements must be TRUE or FALSE".to_string(),
                )
                .into());
            }
            decreasing.push(*value != 0);
        }
    } else {
        return Err(EvalError::Condition(
            "'decreasing' elements must be TRUE or FALSE".to_string(),
        )
        .into());
    }
    let mut n: Option<usize> = None;
    for (pos, key) in keys.iter().enumerate() {
        let Some(len) = vector_length(heap, *key) else {
            return Err(
                EvalError::Condition(format!("argument {} is not a vector", pos + 1)).into(),
            );
        };
        if !sortable(heap, *key) {
            return Err(
                EvalError::Condition(format!("argument {} is not a vector", pos + 1)).into(),
            );
        }
        match n {
            None => n = Some(len),
            Some(prev) if prev != len => {
                return Err(EvalError::Condition("argument lengths differ".to_string()).into());
            }
            _ => {}
        }
    }
    let indices = stable_multi_order(
        heap,
        interner,
        keys,
        &decreasing,
        na_mode,
        if sort_str {
            StringOrder::Radix
        } else {
            StringOrder::Appearance
        },
    )
    .map_err(RSignal::from)?;
    let result = heap.alloc(RObject::Integer(
        indices.iter().map(|i| *i as i32 + 1).collect(),
    ));
    if !group {
        return Ok(result);
    }
    let mut ends: Vec<i32> = Vec::new();
    let mut max_group = 0i32;
    let mut run = 1i32;
    for pos in 1..=indices.len() {
        let same = if pos < indices.len() {
            let a = indices[pos - 1];
            let b = indices[pos];
            keys.iter().all(|key| {
                let am = atomic_is_missing(heap, interner, *key, a);
                let bm = atomic_is_missing(heap, interner, *key, b);
                (am && bm)
                    || (!am
                        && !bm
                        && atomic_compare_elements(heap, interner, *key, a, b)
                            == Some(std::cmp::Ordering::Equal))
            })
        } else {
            false
        };
        if same {
            run += 1;
        } else {
            ends.push(pos as i32);
            max_group = max_group.max(run);
            run = 1;
        }
    }
    if indices.is_empty() {
        max_group = r_core::object::NA_INTEGER;
    }
    let ends_obj = heap.alloc(RObject::Integer(ends));
    let result =
        copy_with_attrib(heap, interner, result, "ends", ends_obj).map_err(RSignal::from)?;
    let max_obj = heap.alloc(RObject::Integer(vec![max_group]));
    let result =
        copy_with_attrib(heap, interner, result, "maxgrpn", max_obj).map_err(RSignal::from)?;
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("grouping"),
        interner.intern_string("integer"),
    ]));
    copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from)
}

// The order and number of comparisons are observable through [.class
// and Ops.class. Use GNU sort.c's indexed Shell sort for object keys and
// propagate errors immediately, including from the subsequent tie scan.
fn rank_object_order(
    order: &mut [usize],
    mut compare: impl FnMut(usize, usize) -> Result<std::cmp::Ordering, RSignal>,
) -> Result<(), RSignal> {
    const GAPS: [usize; 16] = [
        1073790977, 268460033, 67121153, 16783361, 4197377, 1050113, 262913, 65921, 16577, 4193,
        1073, 281, 77, 23, 8, 1,
    ];
    for gap in GAPS {
        for i in gap..order.len() {
            let key = order[i];
            let mut j = i;
            while j >= gap {
                let prev = order[j - gap];
                if !compare(prev, key)?.then(prev.cmp(&key)).is_gt() {
                    break;
                }
                order[j] = prev;
                j -= gap;
            }
            order[j] = key;
        }
    }
    Ok(())
}

/// GNU's rank(x, length, ties.method) internal entry — average/min/max
/// ties over the NA-stripped vector supplied by the R-level rank closure.
pub fn rank_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let x = operands[0];
    let object = get_attrib(heap, interner, x, "class").is_some();
    if !object && matches!(heap.object(x), Some(RObject::Raw(_))) {
        return Err(EvalError::Condition("raw vectors cannot be sorted".to_string()).into());
    }
    let n = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => {
            vals.first().copied().unwrap_or(r_core::object::NA_INTEGER) as i64
        }
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(f64::NAN) as i64,
        _ => r_core::object::NA_INTEGER as i64,
    };
    if n < 0 || n == r_core::object::NA_INTEGER as i64 {
        return Err(EvalError::Condition("invalid 'length(xx)' value".to_string()).into());
    }
    let ties = string_operand(heap, interner, operands[2]).unwrap_or_else(|| "average".to_string());
    if !matches!(ties.as_str(), "average" | "min" | "max") {
        return Err(EvalError::Condition(
            "invalid ties.method for rank() [should never happen]".to_string(),
        )
        .into());
    }
    let len = vector_length(heap, x).unwrap_or(0).min(n as usize);
    if !object {
        if let Some(kind) = unsupported_comparison(heap, x) {
            if len > 1 {
                return Err(comparison_error(kind, "greater").into());
            }
        } else if !sortable(heap, x) {
            return Err(
                EvalError::Condition("only atomic vectors can be sorted".to_string()).into(),
            );
        }
    }
    // rank() removes missing values before calling .Internal. Reuse the
    // stable numeric order only for complete slices. Direct internal calls
    // can supply a prefix or missing values with different ordering rules.
    let dense = !object
        && match heap.object(x) {
            Some(RObject::Real(v)) => v.len() == len && !v.iter().any(|x| x.is_nan()),
            Some(RObject::Integer(v) | RObject::Logical(v)) => {
                v.len() == len && !v.contains(&r_core::object::NA_INTEGER)
            }
            _ => false,
        };
    let mut order = if dense && let Some(indices) = numeric_order(heap, x, false, Some(true)) {
        indices
    } else {
        let mut order: Vec<_> = (0..len).collect();
        if !object {
            order.sort_by(|&a, &b| {
                atomic_compare_elements(heap, interner, x, a, b)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.cmp(&b))
            });
        }
        order
    };
    let mut compare = |i: usize, j: usize| -> Result<std::cmp::Ordering, RSignal> {
        if !object {
            return Ok(atomic_compare_elements(heap, interner, x, i, j)
                .unwrap_or(std::cmp::Ordering::Equal));
        }
        let locals = heap.eval.eval_roots.frame();
        let gt = interner.intern_symbol(".gt");
        let fun = evaluation::name_sym_obj(heap, interner, gt);
        let left = heap.alloc(RObject::Integer(vec![(i + 1) as i32]));
        let right = heap.alloc(RObject::Integer(vec![(j + 1) as i32]));
        let mut tail = ValueId::NIL;
        for car in [right, left, x] {
            tail = heap.alloc(RObject::Pairlist {
                car,
                cdr: tail,
                tag: ValueId::NIL,
            });
        }
        let call = locals.protect(heap.alloc(RObject::Language {
            car: fun,
            cdr: tail,
            tag: ValueId::NIL,
        }));
        let result = eval(heap, interner, call, caller_env)?;
        let sign = match heap.object(result) {
            Some(RObject::Integer(v) | RObject::Logical(v)) => v.first().copied(),
            Some(RObject::Real(v)) => v.first().map(|&x| x as i32),
            _ => None,
        };
        Ok(sign.unwrap_or(r_core::object::NA_INTEGER).cmp(&0))
    };
    if object {
        rank_object_order(&mut order, &mut compare)?;
    }
    let average = ties == "average";
    let mut ranks_real = vec![0.0; if average { len } else { 0 }];
    let mut ranks_int = vec![0i32; if average { 0 } else { len }];
    let mut cursor = 0usize;
    while cursor < order.len() {
        let mut end = cursor + 1;
        while end < order.len() && compare(order[end - 1], order[end])?.is_eq() {
            end += 1;
        }
        for &idx in &order[cursor..end] {
            if average {
                ranks_real[idx] = (cursor + end + 1) as f64 / 2.0;
            } else if ties == "min" {
                ranks_int[idx] = cursor as i32 + 1;
            } else {
                ranks_int[idx] = end as i32;
            }
        }
        cursor = end;
    }
    if average {
        Ok(heap.alloc(RObject::Real(ranks_real)))
    } else {
        Ok(heap.alloc(RObject::Integer(ranks_int)))
    }
}
