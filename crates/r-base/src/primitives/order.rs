use super::*;

#[derive(Clone)]
enum SortScalar {
    Int(i32),
    Real(f64),
    Complex(f64, f64),
    Text(String),
}

fn sort_scalars(heap: &Heap, interner: &SymbolInterner, x: ValueId) -> Option<Vec<SortScalar>> {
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

fn compare_sort_scalars(collate: &str, a: &SortScalar, b: &SortScalar) -> std::cmp::Ordering {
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

fn rebuild_sort_value(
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

fn atomic_is_missing(heap: &Heap, interner: &SymbolInterner, x: ValueId, index: usize) -> bool {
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

fn atomic_compare_elements(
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
enum StringOrder {
    Locale,
    Radix,
    Appearance,
}

/// Stable multi-key ordering shared by GNU's order and radixsort internal
/// entries. Missing placement is controlled by na.last before the key-wise
/// decreasing reversal; ties retain original position exactly as R's
/// index-tiebreaking shell/radix arrangements answer.
fn unsupported_comparison(heap: &Heap, key: ValueId) -> Option<&'static str> {
    match heap.object(key) {
        Some(RObject::List(_)) => Some("list"),
        Some(RObject::Expression(_)) => Some("expression"),
        Some(RObject::Raw(_)) => Some("raw"),
        _ => None,
    }
}

fn comparison_error(kind: &str, routine: &str) -> EvalError {
    EvalError::Condition(format!("unimplemented type '{kind}' in '{routine}'\n"))
}

fn stable_multi_order(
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

fn permute_atomic_value(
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
        if unsupported_comparison(heap, *key).is_none()
            && sort_scalars(heap, interner, *key).is_none()
        {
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
        if sort_scalars(heap, interner, *key).is_none() {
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
        } else if sort_scalars(heap, interner, x).is_none() {
            return Err(
                EvalError::Condition("only atomic vectors can be sorted".to_string()).into(),
            );
        }
    }
    let mut order: Vec<usize> = (0..len).collect();
    if !object {
        order.sort_by(|&a, &b| {
            atomic_compare_elements(heap, interner, x, a, b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
    }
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
    let mut ranks_real = vec![0.0; len];
    let mut ranks_int = vec![0i32; len];
    let mut cursor = 0usize;
    while cursor < order.len() {
        let mut end = cursor + 1;
        while end < order.len() && compare(order[end - 1], order[end])?.is_eq() {
            end += 1;
        }
        for &idx in order.iter().take(end).skip(cursor) {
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

/// `which(x)` — 1-based positions of TRUE entries, GNU exactly; NA
/// positions drop out.
/// GNU do_which: TRUE positions of a logical vector, carrying the
/// matching subset of its names.
pub fn which_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let positions: Vec<usize> = match heap.object(value) {
        Some(RObject::Logical(values)) => values
            .iter()
            .enumerate()
            .filter(|(_, v)| **v == 1)
            .map(|(i, _)| i)
            .collect(),
        _ => {
            return Err(
                EvalError::Condition("argument to 'which' is not logical".to_string()).into(),
            );
        }
    };
    let names = match get_attrib(heap, interner, value, "names") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(names)) => {
                Some(positions.iter().map(|&i| names[i]).collect::<Vec<_>>())
            }
            _ => None,
        },
        None => None,
    };
    let out: Vec<i32> = positions.iter().map(|&i| (i + 1) as i32).collect();
    let result = heap.alloc(RObject::Integer(out));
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
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let breaks = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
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
    let n = breaks.len();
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
            let mut count = 0i32;
            for b in &breaks {
                let inside = if left_open { *b < *x } else { *b <= *x };
                if inside {
                    count += 1;
                } else {
                    break;
                }
            }
            count
        })
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

pub(super) fn is_unsorted_builtin(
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
