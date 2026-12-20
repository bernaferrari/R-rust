//! Real LAPACK operations for Cholesky factors, determinants and eigenvalues.
//! Matrices use R's column-major storage throughout.
use super::*;
use r_core::object::{NA_INTEGER, NA_REAL_BITS};
use r_core::prim::{eval_args_rooted, vector_length};

pub(super) fn internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = splice_internal_dots(heap, interner, args, caller);
    roots.protect(args);
    let count = raw_args(heap, args).len();
    // .Internal evaluates even surplus arguments before checking arity.
    let values = eval_args_rooted(heap, interner, args, caller, count, &roots)?;
    let answer = match (name, values.as_slice()) {
        ("La_rs", &[a, flag]) => eigen_symmetric(heap, interner, caller, a, flag),
        ("det_ge_real", &[a, flag]) => det_ge_real(heap, interner, caller, a, flag),
        ("La_chol", &[a, pivot, tol]) => chol(heap, interner, caller, a, pivot, tol),
        ("La_chol2inv", &[a, size]) => chol2inv(heap, interner, caller, a, size),
        _ => {
            let noun = if count == 1 { "argument" } else { "arguments" };
            let expected = if name == "La_chol" { 3 } else { 2 };
            Err(EvalError::Condition(format!(
                "{count} {noun} passed to .Internal({name}) which requires {expected}"
            ))
            .into())
        }
    };
    if matches!(answer, Err(RSignal::Error(_))) && heap.conditions.error_call == ValueId::NIL {
        let call = r_core::apply::condition_call(heap, interner);
        r_core::eval::set_error_call(heap, interner, call);
    }
    if answer.is_ok() {
        heap.eval.visible = true;
    }
    answer
}

fn invalid_matrix() -> RSignal {
    EvalError::Condition("'a' must be a numeric matrix".into()).into()
}

fn dimensions(
    heap: &Heap,
    interner: &SymbolInterner,
    a: ValueId,
) -> Result<(usize, usize), RSignal> {
    let dim = get_attrib(heap, interner, a, "dim").ok_or_else(invalid_matrix)?;
    let Some(RObject::Integer(dims)) = heap.object(dim) else {
        return Err(EvalError::Condition("non-integer dims".into()).into());
    };
    let &[rows, cols] = dims.as_slice() else {
        return Err(invalid_matrix());
    };
    let rows = usize::try_from(rows).map_err(|_| invalid_matrix())?;
    let cols = usize::try_from(cols).map_err(|_| invalid_matrix())?;
    let len = rows.checked_mul(cols).ok_or_else(invalid_matrix)?;
    if vector_length(heap, a) != Some(len) {
        return Err(invalid_matrix());
    }
    Ok((rows, cols))
}

#[derive(Default)]
struct Coercion {
    invalid: bool,
    imaginary: bool,
    range: bool,
}

impl Coercion {
    // Lapack.c uses asReal/asInteger, which read only the first element.
    fn read(&mut self, heap: &Heap, interner: &SymbolInterner, value: ValueId, i: usize) -> f64 {
        let na = f64::from_bits(NA_REAL_BITS);
        match heap.object(value) {
            Some(RObject::Real(x)) => x.get(i).copied().unwrap_or(na),
            Some(RObject::Integer(x) | RObject::Logical(x)) => match x.get(i) {
                Some(&v) if v != NA_INTEGER => f64::from(v),
                _ => na,
            },
            Some(RObject::Raw(x)) => x.get(i).map_or(na, |&v| f64::from(v)),
            Some(RObject::Complex(x)) => match x.get(i) {
                Some(z) if !z.r.is_nan() && !z.i.is_nan() => {
                    self.imaginary |= z.i != 0.0;
                    z.r
                }
                _ => na,
            },
            Some(RObject::String(x)) => {
                let Some(&v) = x.get(i) else {
                    return na;
                };
                let text = interner.string_text(v);
                if text == "\0NA" || text.trim().is_empty() {
                    return na;
                }
                parse_gnu_double(text).unwrap_or_else(|| {
                    self.invalid = true;
                    na
                })
            }
            _ => na,
        }
    }

    fn warn(
        self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        caller: ValueId,
    ) -> Result<(), RSignal> {
        for (present, message) in [
            (self.invalid, "NAs introduced by coercion"),
            (self.range, "NAs introduced by coercion to integer range"),
            (self.imaginary, "imaginary parts discarded in coercion"),
        ] {
            if present {
                signal_warning(heap, interner, message, caller)?;
            }
        }
        Ok(())
    }
}

fn integer(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    value: ValueId,
) -> Result<i32, RSignal> {
    let mut coercion = Coercion::default();
    let x = coercion.read(heap, interner, value, 0);
    let out = if x.is_nan() {
        NA_INTEGER
    } else if x <= f64::from(i32::MIN) || x >= 2147483648.0 {
        coercion.range = true;
        NA_INTEGER
    } else {
        x as i32
    };
    coercion.warn(heap, interner, caller)?;
    Ok(out)
}

fn real_data(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
) -> Result<Vec<f64>, RSignal> {
    let len = vector_length(heap, a).ok_or_else(invalid_matrix)?;
    heap.check_allocation(len, size_of::<f64>())?;
    copy_real_data(heap, interner, caller, a, len)
}

// The caller has already validated the length and admitted the copy.
fn copy_real_data(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
    len: usize,
) -> Result<Vec<f64>, RSignal> {
    let mut coercion = Coercion::default();
    let data = match heap.object(a) {
        Some(RObject::Real(data)) => data.clone(),
        Some(RObject::List(items)) => {
            let mut data = Vec::with_capacity(len);
            for &item in items {
                if vector_length(heap, item).unwrap_or(0) > 1
                    || matches!(heap.object(item), Some(RObject::List(_)))
                {
                    return Err(EvalError::Condition(
                        "'list' object cannot be coerced to type 'double'".into(),
                    )
                    .into());
                }
                data.push(coercion.read(heap, interner, item, 0));
            }
            data
        }
        _ => (0..len)
            .map(|i| coercion.read(heap, interner, a, i))
            .collect(),
    };
    coercion.warn(heap, interner, caller)?;
    Ok(data)
}

// Lapack.c reads only the first element of the logical flag.
fn logical_flag(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<bool> {
    match heap.object(value)? {
        RObject::String(x) => match interner.string_text(*x.first()?) {
            "TRUE" | "True" | "T" | "true" => Some(true),
            "FALSE" | "False" | "F" | "false" => Some(false),
            _ => None,
        },
        RObject::Complex(x) => {
            let z = x.first()?;
            (!z.r.is_nan() && !z.i.is_nan()).then_some(z.r != 0.0 || z.i != 0.0)
        }
        RObject::Raw(x) => Some(*x.first()? != 0),
        _ => super::coercion::first_as_logical(heap, value)
            .filter(|&x| x != NA_INTEGER)
            .map(|x| x != 0),
    }
}

fn eigen_symmetric(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
    flag: ValueId,
) -> EvalResult {
    let bad = || EvalError::TypeError("'x' must be a square numeric matrix");
    let (rows, n) = dimensions(heap, interner, a).map_err(|_| bad())?;
    if rows != n || n == 0 {
        return Err(bad().into());
    }
    let only_values = logical_flag(heap, interner, flag)
        .ok_or(EvalError::TypeError("invalid 'only.values' argument"))?;
    let len = n * n;
    // dimensions() verified the square and input length. In addition
    // to the copy, basis and three reduction vectors, vector jobs can
    // need seven linear buffers for the shifted tridiagonal solver.
    let elements = len
        .saturating_mul(if only_values { 1 } else { 2 })
        .saturating_add(n.saturating_mul(if only_values || n < 3 { 3 } else { 10 }));
    let workspace = heap.reserve_workspace(elements.saturating_mul(size_of::<f64>()))?;
    let mut matrix = copy_real_data(heap, interner, caller, a, len)?;
    let mut vectors = (!only_values).then(|| vec![0.0; len]);
    let values = r_stats::symmetric_eigen(&mut matrix, n, vectors.as_deref_mut(), || {
        heap.check_numerical_limits()
    })?
    .ok_or(EvalError::TypeError("symmetric eigen decomposition failed"))?;
    drop(matrix);
    drop(workspace);
    let frame = heap.eval.eval_roots.frame();
    let values = frame.protect(heap.alloc(RObject::Real(values)));
    let mut fields = vec![("values", values)];
    if let Some(data) = vectors {
        let dim = frame.protect(heap.alloc(RObject::Integer(vec![n as i32, n as i32])));
        let empty = frame.protect(heap.alloc(RObject::Real(Vec::new())));
        let attrs = frame.protect(copy_with_attrib(heap, interner, empty, "dim", dim)?);
        let out = frame.protect(heap.alloc(RObject::Real(data)));
        copy_shallow_attributes(heap, attrs, out);
        fields.push(("vectors", out));
    }
    named_list(heap, interner, fields)
}

fn det_ge_real(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
    logarithm: ValueId,
) -> EvalResult {
    let (m, n) = dimensions(heap, interner, a)?;
    let use_log = logical_flag(heap, interner, logarithm)
        .ok_or_else(|| EvalError::Condition("argument 'logarithm' must be logical".into()))?;
    let mut lu = real_data(heap, interner, caller, a)?;
    if m != n {
        return Err(EvalError::Condition("'a' must be a square matrix".into()).into());
    }
    heap.check_allocation(n, n * size_of::<f64>() + size_of::<usize>())?;
    let (info, pivots) =
        crate::lapack::dgetrf(n, n, &mut lu, n.max(1), || heap.check_numerical_limits())?;
    if info < 0 {
        return Err(EvalError::Condition(format!(
            "error code {info} from Lapack routine 'dgetrf'"
        ))
        .into());
    }
    let mut sign = 1;
    let mut modulus = if use_log { 0.0 } else { 1.0 };
    if info > 0 {
        modulus = if use_log { f64::NEG_INFINITY } else { 0.0 };
    } else {
        for (i, pivot) in pivots.into_iter().enumerate() {
            if pivot != i {
                sign = -sign;
            }
            let d = lu[i * (n + 1)];
            if use_log {
                // Summing in pivot order avoids overflow and preserves small
                // changes in log determinants between successive AR fits.
                modulus += d.abs().ln();
                if d < 0.0 {
                    sign = -sign;
                }
            } else {
                modulus *= d;
            }
        }
        if !use_log && modulus < 0.0 {
            sign = -sign;
            modulus = -modulus;
        }
    }
    let flag = heap.alloc(RObject::Logical(vec![i32::from(use_log)]));
    let value = heap.alloc(RObject::Real(vec![modulus]));
    let value = copy_with_attrib(heap, interner, value, "logarithm", flag)?;
    let sign = heap.alloc(RObject::Integer(vec![sign]));
    let result =
        r_core::prim::named_list(heap, interner, vec![("modulus", value), ("sign", sign)])?;
    let class = heap.alloc(RObject::String(vec![interner.intern_string("det")]));
    Ok(copy_with_attrib(heap, interner, result, "class", class)?)
}

// DPOTRF2: factor the leading block, solve U11' U12 = A12, then
// subtract U12' U12 before factoring the trailing block. The failing
// minor is reported in the original matrix's one-based coordinates.
fn factor(heap: &Heap, a: &mut [f64], n: usize, start: usize, end: usize) -> Result<(), RSignal> {
    if end - start == 1 {
        let d = &mut a[start * (n + 1)];
        if *d <= 0.0 || d.is_nan() {
            return Err(EvalError::Condition(format!(
                "the leading minor of order {} is not positive",
                start + 1
            ))
            .into());
        }
        *d = d.sqrt();
        return Ok(());
    }
    let mid = start + (end - start) / 2;
    factor(heap, a, n, start, mid)?;
    // Solve independent right-hand sides together on arm64. Interleave
    // the column reductions without changing the subtraction order.
    #[cfg(target_arch = "aarch64")]
    let tail = {
        let mut j = mid;
        while j + 4 <= end {
            heap.check_numerical_limits()?;
            for i in start..mid {
                let col = j * n;
                let mut v = [
                    a[col + i],
                    a[col + n + i],
                    a[col + 2 * n + i],
                    a[col + 3 * n + i],
                ];
                let (b, c, d, e) = (
                    &a[col + start..col + i],
                    &a[col + n + start..col + n + i],
                    &a[col + 2 * n + start..col + 2 * n + i],
                    &a[col + 3 * n + start..col + 3 * n + i],
                );
                for (k, &u) in a[i * n + start..i * n + i].iter().enumerate() {
                    v[0] -= u * b[k];
                    v[1] -= u * c[k];
                    v[2] -= u * d[k];
                    v[3] -= u * e[k];
                }
                for (lane, x) in v.into_iter().enumerate() {
                    a[(j + lane) * n + i] = x / a[i * n + i];
                }
            }
            j += 4;
        }
        j
    };
    #[cfg(not(target_arch = "aarch64"))]
    let tail = mid;
    for j in tail..end {
        heap.check_numerical_limits()?;
        for i in start..mid {
            let mut x = a[i + j * n];
            for (&u, &v) in a[i * n + start..i * n + i]
                .iter()
                .zip(&a[j * n + start..j * n + i])
            {
                x -= u * v;
            }
            a[i + j * n] = x / a[i + i * n];
        }
    }
    for j in mid..end {
        heap.check_numerical_limits()?;
        // Four adjacent entries in the upper triangle share column j.
        #[cfg(target_arch = "aarch64")]
        let tail = {
            let mut i = mid;
            while i + 4 <= j + 1 {
                let [b, c, d, e] = std::array::from_fn(|lane| {
                    let col = (i + lane) * n;
                    &a[col + start..col + mid]
                });
                let mut dots = [-0.0; 4];
                for (k, &v) in a[j * n + start..j * n + mid].iter().enumerate() {
                    dots[0] += b[k] * v;
                    dots[1] += c[k] * v;
                    dots[2] += d[k] * v;
                    dots[3] += e[k] * v;
                }
                for (value, dot) in a[j * n + i..][..4].iter_mut().zip(dots) {
                    *value -= dot;
                }
                i += 4;
            }
            i
        };
        #[cfg(not(target_arch = "aarch64"))]
        let tail = mid;
        for i in tail..=j {
            let dot = a[i * n + start..i * n + mid]
                .iter()
                .zip(&a[j * n + start..j * n + mid])
                .map(|(&u, &v)| u * v)
                .sum::<f64>();
            a[i + j * n] -= dot;
        }
    }
    factor(heap, a, n, mid, end)
}

// DPSTF2 swaps only the referenced upper triangle, including previously
// computed rows. A nonsymmetric lower triangle must never enter a pivot.
fn pivoted(heap: &Heap, a: &mut [f64], n: usize, tol: f64) -> Result<(Vec<i32>, usize), RSignal> {
    // Account for the factor's owned buffer along with both work vectors.
    heap.check_allocation(n, (n + 1) * size_of::<f64>() + size_of::<i32>())?;
    let mut order: Vec<_> = (1..=n as i32).collect();
    let mut sums = vec![0.0; n];
    let mut stop = tol;
    for j in 0..n {
        heap.check_numerical_limits()?;
        let mut best = j;
        let mut diag = f64::NAN;
        for i in j..n {
            if j > 0 {
                let x = a[j - 1 + i * n];
                sums[i] += x * x;
            }
            let d = a[i + i * n] - sums[i];
            if i == j || d > diag || (j > 0 && diag.is_nan() && !d.is_nan()) {
                diag = d;
                best = i;
            }
        }
        // The first pivot is tested against zero, even for user tolerance.
        let threshold = if j == 0 { 0.0 } else { stop };
        if diag.is_nan() || diag <= threshold {
            for col in j..n {
                a[col * n + j..=col * n + col].fill(0.0);
            }
            return Ok((order, j));
        }
        if j == 0 && tol < 0.0 {
            stop = n as f64 * (f64::EPSILON / 2.0) * diag;
        }
        if best != j {
            a[best + best * n] = a[j + j * n];
            for i in 0..j {
                a.swap(i + j * n, i + best * n);
            }
            for i in j + 1..best {
                a.swap(j + i * n, i + best * n);
            }
            for i in best + 1..n {
                a.swap(j + i * n, best + i * n);
            }
            sums.swap(j, best);
            order.swap(j, best);
        }
        let root = diag.sqrt();
        a[j + j * n] = root;
        for i in j + 1..n {
            let dot = (0..j).map(|k| a[k + j * n] * a[k + i * n]).sum::<f64>();
            a[j + i * n] = (a[j + i * n] - dot) * root.recip();
        }
    }
    Ok((order, n))
}

fn permute_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    attrs: ValueId,
    order: &[i32],
) -> EvalResult {
    let Some(names) = get_attrib(heap, interner, attrs, "dimnames") else {
        return Ok(attrs);
    };
    let Some(RObject::List(dn)) = heap.object(names) else {
        return Ok(attrs);
    };
    let Some(&cols) = dn.get(1) else {
        return Ok(attrs);
    };
    let Some(RObject::String(labels)) = heap.object(cols) else {
        return Ok(attrs);
    };
    if labels.len() != order.len() {
        return Err(invalid_matrix());
    }
    let labels = order.iter().map(|&i| labels[i as usize - 1]).collect();
    let mut dn = dn.clone();
    let replacement = heap.alloc(RObject::String(labels));
    copy_shallow_attributes(heap, cols, replacement);
    dn[1] = replacement;
    let new_names = heap.alloc(RObject::List(dn));
    copy_shallow_attributes(heap, names, new_names);
    Ok(copy_with_attrib(
        heap, interner, attrs, "dimnames", new_names,
    )?)
}

fn chol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
    pivot: ValueId,
    tol: ValueId,
) -> EvalResult {
    let (m, n) = dimensions(heap, interner, a)?;
    let mut data = real_data(heap, interner, caller, a)?;
    if m != n {
        return Err(EvalError::Condition("'a' must be a square matrix".into()).into());
    }
    if n == 0 {
        return Err(EvalError::Condition("'a' must have dims > 0".into()).into());
    }
    for col in 0..n {
        data[col * n + col + 1..(col + 1) * n].fill(0.0);
    }
    // Build metadata separately so adding each attribute does not clone
    // the entire factor. List-to-real coercion drops the input attributes.
    let mut attrs = heap.alloc(RObject::Real(Vec::new()));
    if !matches!(heap.object(a), Some(RObject::List(_))) {
        copy_shallow_attributes(heap, a, attrs);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(attrs);
    match integer(heap, interner, caller, pivot)? {
        0 => factor(heap, &mut data, n, 0, n)?,
        1 => {
            let mut coercion = Coercion::default();
            let tol = coercion.read(heap, interner, tol, 0);
            coercion.warn(heap, interner, caller)?;
            let (order, rank) = pivoted(heap, &mut data, n, tol)?;
            if rank < n {
                signal_warning(
                    heap,
                    interner,
                    "the matrix is either rank-deficient or not positive definite",
                    caller,
                )?;
            }
            attrs = permute_names(heap, interner, attrs, &order)?;
            let piv = heap.alloc(RObject::Integer(order));
            attrs = copy_with_attrib(heap, interner, attrs, "pivot", piv)?;
            let rank = heap.alloc(RObject::Integer(vec![rank as i32]));
            attrs = copy_with_attrib(heap, interner, attrs, "rank", rank)?;
        }
        _ => return Err(EvalError::Condition("invalid 'pivot' value".into()).into()),
    }
    let result = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, attrs, result);
    let s4 = heap.get(a).is_some_and(|slot| slot.flags.s4());
    if let Some(slot) = heap.get_mut(result) {
        slot.flags.set_s4(s4);
    }
    Ok(result)
}

fn chol2inv(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    a: ValueId,
    size: ValueId,
) -> EvalResult {
    let size = integer(heap, interner, caller, size)?;
    if size < 1 {
        return Err(
            EvalError::Condition("'size' argument must be a positive integer".into()).into(),
        );
    }
    let n = size as usize;
    let scalar = n == 1
        && matrix_rows_cols(heap, interner, a).is_none()
        && matches!(heap.object(a), Some(RObject::Real(x)) if !x.is_empty());
    let (rows, cols) = if scalar {
        (1, 1)
    } else {
        dimensions(heap, interner, a)?
    };
    // Coercion warnings precede the size diagnostics, even when the
    // requested leading block will ultimately be rejected.
    let converted = if matches!(heap.object(a), Some(RObject::Real(_))) {
        None
    } else {
        Some(real_data(heap, interner, caller, a)?)
    };
    if n > cols {
        return Err(EvalError::Condition(format!("'size' cannot exceed ncol(x) = {cols}")).into());
    }
    if n > rows {
        return Err(EvalError::Condition(format!("'size' cannot exceed nrow(x) = {rows}")).into());
    }
    // The checked matrix dimensions bound this square on 32-bit targets.
    let work = (n * n)
        .checked_add(converted.as_ref().map_or(0, Vec::len))
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(work, size_of::<f64>())?;
    let mut data = vec![0.0; n * n];
    let input = match (converted.as_ref(), heap.object(a)) {
        (Some(x), _) | (None, Some(RObject::Real(x))) => x,
        _ => return Err(invalid_matrix()),
    };
    for j in 0..n {
        if input[j + j * rows] == 0.0 {
            let i = j + 1;
            return Err(EvalError::Condition(format!(
                "element ({i}, {i}) is zero, so the inverse cannot be computed"
            ))
            .into());
        }
        data[j * n..=j * n + j].copy_from_slice(&input[j * rows..=j * rows + j]);
    }
    drop(converted);
    invert(heap, &mut data, n)?;
    let dim = heap.alloc(RObject::Integer(vec![size, size]));
    let empty = heap.alloc(RObject::Real(Vec::new()));
    let attrs = copy_with_attrib(heap, interner, empty, "dim", dim)?;
    let out = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, attrs, out);
    Ok(out)
}

// DPOTRI first inverts U (DTRTI2), then forms U^-1 U^-T (DLAUU2).
// Both operations overwrite the upper triangle in increasing column order.
fn invert(heap: &Heap, a: &mut [f64], n: usize) -> Result<(), RSignal> {
    for j in 0..n {
        heap.check_numerical_limits()?;
        let d = a[j + j * n].recip();
        a[j + j * n] = d;
        for k in 0..j {
            let x = a[k + j * n];
            if x != 0.0 {
                for i in 0..k {
                    a[i + j * n] += x * a[i + k * n];
                }
                a[k + j * n] *= a[k + k * n];
            }
        }
        for i in 0..j {
            a[i + j * n] *= -d;
        }
    }
    for j in 0..n {
        heap.check_numerical_limits()?;
        for i in 0..=j {
            let dot = (j..n).map(|k| a[i + k * n] * a[j + k * n]).sum::<f64>();
            a[i + j * n] = dot;
            a[j + i * n] = dot;
        }
    }
    Ok(())
}
