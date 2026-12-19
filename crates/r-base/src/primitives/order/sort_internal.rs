//! Internal sorting primitives: `sort`, `qsort`, `psort`, `sorted_fpass`, and `wrap_meta`.

use super::super::*;
use super::keys::{
    SortScalar, atomic_compare_elements, atomic_is_missing, compare_sort_scalars,
    permute_atomic_value, rebuild_sort_value, sort_scalars,
};

/// GNU's internal sorted_fpass entry. rport does not carry ALTREP sortedness
/// metadata, so the fastpass can never fire; returning FALSE is the exact
/// conservative answer until ALTREP exists.
pub fn sorted_fpass_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args(heap, interner, args, caller_env, 3)?;
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

/// GNU's wrap_meta entry as a no-op shape: without ALTREP metadata the
/// vector passes through unchanged while preserving the internal contract.
pub fn wrap_meta_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    Ok(operands[0])
}

/// .Internal(sort(x, decreasing)) — duplicate the atomic payload, strip all
/// attributes, and sort it in the requested direction.
pub fn sort_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    if x == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    if matches!(heap.object(x), Some(RObject::Raw(_))) {
        return Err(EvalError::Condition("raw vectors cannot be sorted".to_string()).into());
    }
    if sort_scalars(heap, interner, x).is_none() {
        return Err(EvalError::Condition("only atomic vectors can be sorted".to_string()).into());
    }
    let decreasing = logical_or_na(heap, operands[1]);
    if decreasing.is_none() {
        return Err(EvalError::Condition("'decreasing' must be TRUE or FALSE".to_string()).into());
    }
    let decreasing = decreasing == Some(true);
    let n = vector_length(heap, x).unwrap_or(0);
    let mut indices: Vec<usize> = (0..n).collect();
    indices.sort_by(|&a, &b| {
        use std::cmp::Ordering;
        let am = atomic_is_missing(heap, interner, x, a);
        let bm = atomic_is_missing(heap, interner, x, b);
        let ord = match (am, bm) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                let plain =
                    atomic_compare_elements(heap, interner, x, a, b).unwrap_or(Ordering::Equal);
                if decreasing { plain.reverse() } else { plain }
            }
        };
        ord.then(a.cmp(&b))
    });
    permute_atomic_value(heap, interner, x, &indices).map_err(RSignal::from)
}

fn qsort_less(a: &SortScalar, b: &SortScalar) -> bool {
    match (a, b) {
        (SortScalar::Int(x), SortScalar::Int(y)) => x < y,
        (SortScalar::Real(x), SortScalar::Real(y)) => x < y,
        _ => false,
    }
}

fn qsort_less_equal(a: &SortScalar, b: &SortScalar) -> bool {
    match (a, b) {
        (SortScalar::Int(x), SortScalar::Int(y)) => x <= y,
        (SortScalar::Real(x), SortScalar::Real(y)) => x <= y,
        _ => false,
    }
}

fn qsort_greater(a: &SortScalar, b: &SortScalar) -> bool {
    match (a, b) {
        (SortScalar::Int(x), SortScalar::Int(y)) => x > y,
        (SortScalar::Real(x), SortScalar::Real(y)) => x > y,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QsortState {
    L10,
    L20,
    L80,
    L100,
}

/// The common tail after qsort-body.c's partition and segment-pop labels.
/// Long segments partition again through L20 without advancing the pivot
/// generator; the original segment's lower bound restarts through L10;
/// every other short segment enters the L100 insertion pass.
fn qsort_tail(i: &mut usize, j: usize, ii: usize) -> QsortState {
    if j - *i > 10 {
        QsortState::L20
    } else if *i == ii {
        QsortState::L10
    } else {
        *i -= 1;
        QsortState::L100
    }
}

/// Singleton's modified Hoare quicksort exactly as qsort-body.c arranges,
/// including its observable tie permutation. The slices are one-based: slot
/// zero is sentinel padding and the L10/L20/L80/L100 states transcribe the
/// C labels without re-ordering arithmetic or comparisons.
fn qsort_singleton(v: &mut [SortScalar], index: &mut [usize], first: usize, last: usize) {
    let mut il = [0usize; 40];
    let mut iu = [0usize; 40];
    let mut r = 0.375f64;
    let mut i = first;
    let mut j = last;
    let ii = i;
    let mut m = 1usize;
    let mut state = QsortState::L10;

    loop {
        match state {
            QsortState::L10 => {
                if i < j {
                    if r < 0.5898437 {
                        r += 0.0390625;
                    } else {
                        r -= 0.21875;
                    }
                    state = QsortState::L20;
                } else {
                    state = QsortState::L80;
                }
            }
            QsortState::L20 => {
                let mut k = i;
                let ij = i + ((j - i) as f64 * r) as usize;
                let mut it = index[ij];
                let mut vt = v[ij].clone();
                if qsort_greater(&v[i], &vt) {
                    index[ij] = index[i];
                    index[i] = it;
                    it = index[ij];
                    v[ij] = v[i].clone();
                    v[i] = vt.clone();
                    vt = v[ij].clone();
                }
                let mut l = j;
                if qsort_less(&v[j], &vt) {
                    index[ij] = index[j];
                    index[j] = it;
                    it = index[ij];
                    v[ij] = v[j].clone();
                    v[j] = vt.clone();
                    vt = v[ij].clone();
                    if qsort_greater(&v[i], &vt) {
                        index[ij] = index[i];
                        index[i] = it;
                        it = index[ij];
                        v[ij] = v[i].clone();
                        v[i] = vt.clone();
                        vt = v[ij].clone();
                    }
                }
                let _ = it;
                loop {
                    l -= 1;
                    while qsort_greater(&v[l], &vt) {
                        l -= 1;
                    }
                    let tt = index[l];
                    let vtt = v[l].clone();
                    k += 1;
                    while qsort_less(&v[k], &vt) {
                        k += 1;
                    }
                    if k > l {
                        break;
                    }
                    index[l] = index[k];
                    index[k] = tt;
                    v[l] = v[k].clone();
                    v[k] = vtt;
                }
                m += 1;
                if l - i <= j - k {
                    il[m] = k;
                    iu[m] = j;
                    j = l;
                } else {
                    il[m] = i;
                    iu[m] = l;
                    i = k;
                }
                state = qsort_tail(&mut i, j, ii);
            }
            QsortState::L80 => {
                if m == 1 {
                    return;
                }
                i = il[m];
                j = iu[m];
                m -= 1;
                state = qsort_tail(&mut i, j, ii);
            }
            QsortState::L100 => loop {
                i += 1;
                if i == j {
                    state = QsortState::L80;
                    break;
                }
                let it = index[i + 1];
                let vt = v[i + 1].clone();
                if !qsort_less_equal(&v[i], &vt) {
                    let mut k = i;
                    loop {
                        index[k + 1] = index[k];
                        v[k + 1] = v[k].clone();
                        k -= 1;
                        if !qsort_less(&vt, &v[k]) {
                            break;
                        }
                    }
                    index[k + 1] = it;
                    v[k + 1] = vt;
                }
            },
        }
    }
}

/// GNU's qsort(x, index.return) internal entry for numeric vectors. The
/// answer preserves the input storage type and strips attributes exactly as
/// do_qsort's duplicate-and-clear arrangement.
pub fn qsort_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    let numeric = matches!(
        heap.object(x),
        Some(RObject::Logical(_) | RObject::Integer(_) | RObject::Real(_))
    );
    if !numeric {
        return Err(EvalError::Condition("argument is not a numeric vector".to_string()).into());
    }
    let n = vector_length(heap, x).unwrap_or(0);
    let mut values = sort_scalars(heap, interner, x).unwrap_or_default();
    if n > 1 {
        values.insert(0, values[0].clone());
        let mut one_based: Vec<usize> = (0..=n).collect();
        qsort_singleton(&mut values, &mut one_based, 1, n);
        values.remove(0);
        let indices: Vec<usize> = one_based[1..].iter().map(|i| i - 1).collect();
        let sorted = rebuild_sort_value(heap, interner, x, &values).map_err(RSignal::from)?;
        if logical_or_na(heap, operands[1]) != Some(true) {
            return Ok(sorted);
        }
        let ix = heap.alloc(RObject::Integer(
            indices.iter().map(|i| *i as i32 + 1).collect(),
        ));
        let result = heap.alloc(RObject::List(vec![sorted, ix]));
        let names = heap.alloc(RObject::String(vec![
            interner.intern_string("x"),
            interner.intern_string("ix"),
        ]));
        return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
    }
    let indices: Vec<usize> = (0..n).collect();
    let sorted = rebuild_sort_value(heap, interner, x, &values).map_err(RSignal::from)?;
    if logical_or_na(heap, operands[1]) != Some(true) {
        return Ok(sorted);
    }
    let ix = heap.alloc(RObject::Integer(
        indices.iter().map(|i| *i as i32 + 1).collect(),
    ));
    let result = heap.alloc(RObject::List(vec![sorted, ix]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("x"),
        interner.intern_string("ix"),
    ]));
    copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
}

fn compare_psort_values(collate: &str, a: &SortScalar, b: &SortScalar) -> std::cmp::Ordering {
    compare_sort_scalars(collate, a, b)
}

fn psort_range(collate: &str, values: &mut [SortScalar], lo: isize, hi: isize, k: isize) {
    // GNU's psort_body exactly. The partition cursors are signed because
    // an ordered pivot at the first position leaves j == -1; truncating that
    // sentinel to usize turns the final-order-statistic request into an
    // unbounded scan exactly as the C comment warns.
    let mut left = lo;
    let mut right = hi;
    while left < right {
        let pivot = values[k as usize].clone();
        let mut i = left;
        let mut j = right;
        while i <= j {
            while compare_psort_values(collate, &values[i as usize], &pivot)
                == std::cmp::Ordering::Less
            {
                i += 1;
            }
            while compare_psort_values(collate, &pivot, &values[j as usize])
                == std::cmp::Ordering::Less
            {
                j -= 1;
            }
            if i <= j {
                values.swap(i as usize, j as usize);
                i += 1;
                j -= 1;
            }
        }
        if j < k {
            left = i;
        }
        if k < i {
            right = j;
        }
    }
}

fn psort_indices(collate: &str, values: &mut [SortScalar], lo: isize, hi: isize, ind: &[usize]) {
    // GNU's Psort0 exactly: signed hi - lo < 1 is the recursion guard, so
    // z - 1 may legitimately become -1 at the lower endpoint.
    if ind.is_empty() || hi - lo < 1 {
        return;
    }
    if ind.len() == 1 {
        psort_range(collate, values, lo, hi, ind[0] as isize - 1);
        return;
    }
    let mid = (lo + hi) / 2;
    let mut this = 0usize;
    for (pos, index) in ind.iter().enumerate() {
        if *index as isize - 1 <= mid {
            this = pos;
        }
    }
    let z = ind[this] as isize - 1;
    psort_range(collate, values, lo, hi, z);
    psort_indices(collate, values, lo, z - 1, &ind[..this]);
    psort_indices(collate, values, z + 1, hi, &ind[this + 1..]);
}

/// GNU's psort(x, partial) internal entry — the quickselect path whose
/// requested one-based positions carry their final order statistic.
pub fn psort_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    if matches!(heap.object(x), Some(RObject::Raw(_))) {
        return Err(EvalError::Condition("raw vectors cannot be sorted".to_string()).into());
    }
    let Some(mut values) = sort_scalars(heap, interner, x) else {
        return Err(EvalError::Condition("only atomic vectors can be sorted".to_string()).into());
    };
    let n = values.len();
    let mut ind: Vec<usize> = Vec::new();
    match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => {
            for raw in vals {
                if *raw == r_core::object::NA_INTEGER {
                    return Err(EvalError::Condition("NA index".to_string()).into());
                }
                if *raw < 1 || *raw as usize > n {
                    return Err(EvalError::Condition(format!(
                        "'partial' index {raw} outside bounds"
                    ))
                    .into());
                }
                ind.push(*raw as usize);
            }
        }
        Some(RObject::Real(vals)) => {
            for raw in vals {
                if !raw.is_finite() {
                    return Err(EvalError::Condition("NA or infinite index".to_string()).into());
                }
                let index = *raw as i64;
                if index < 1 || index as usize > n {
                    return Err(EvalError::Condition(format!(
                        "'partial' index {index} outside bounds"
                    ))
                    .into());
                }
                ind.push(index as usize);
            }
        }
        _ => return Err(EvalError::Condition("NA index".to_string()).into()),
    }
    ind.sort_unstable();
    if n > 0 {
        psort_indices(
            &heap.io.locale_collate.clone(),
            &mut values,
            0,
            n as isize - 1,
            &ind,
        );
    }
    rebuild_sort_value(heap, interner, x, &values).map_err(RSignal::from)
}
