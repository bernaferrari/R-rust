use super::*;
use r_core::altrep::{int_elt, real_elt, vector_len};
use r_core::object::{AltrepLogicalType, NA_INTEGER, NA_REAL_BITS, RComplex};
use r_core::support::extended::{Extended, USE_EXTENDED};

/// GNU array.c accumulates in LDOUBLE. Nonfinite values are added in
/// visitation order so a lone NaN is not replaced with an NA sentinel.
#[derive(Clone, Copy, Default)]
struct Total {
    finite: Extended,
    value: f64,
}

impl Total {
    fn add(&mut self, x: f64, by_row: bool) {
        if USE_EXTENDED && x.is_finite() {
            self.finite.add_finite(x);
        } else if x.is_nan() {
            // Addition of two NaNs has no portable payload order. The
            // binary64 row loop in array.c keeps the incoming NaN, while
            // column and extended sums retain NA over ordinary NaN.
            if (by_row && !USE_EXTENDED) || !r_core::object::is_na_real(self.value) {
                self.value = x;
            }
        } else if !self.value.is_nan() {
            self.value += x;
        }
    }

    fn finish(self, mean: bool, count: usize) -> f64 {
        if USE_EXTENDED && self.value.is_finite() {
            if mean {
                self.finite.mean(count)
            } else {
                self.finite.to_f64(false)
            }
        } else if mean && !self.value.is_nan() {
            self.value / count as f64
        } else {
            self.value
        }
    }
}

/// The R wrappers collapse the array into a column-major rectangle. One
/// accumulator per component suffices even for strided rows. A complex
/// element counts only if both its components survive na.rm.
fn reduce<const N: usize, T>(
    heap: &Heap,
    id: PrimitiveId,
    (rows, cols): (usize, usize),
    na_rm: bool,
    read: impl Fn(usize) -> Option<[f64; N]>,
    pack: impl Fn([f64; N]) -> T,
) -> Result<Vec<T>, EvalError> {
    let mean = matches!(id, ROWMEANS | COLMEANS);
    let (len, terms, step, stride) = if matches!(id, COLSUMS | COLMEANS) {
        (cols, rows, rows, 1)
    } else {
        (rows, cols, 1, rows)
    };
    heap.check_allocation(len, size_of::<T>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for k in 0..len {
        if k.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let mut totals = [Total::default(); N];
        let mut count = 0;
        for j in 0..terms {
            if j != 0 && j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            // The product was checked against the vector length before
            // entering either loop, so the final offset is in range.
            let parts =
                read(k * step + j * stride).ok_or(EvalError::TypeError("'x' is too short"))?;
            if na_rm && parts.iter().any(|x| x.is_nan()) {
                continue;
            }
            for (total, x) in totals.iter_mut().zip(parts) {
                total.add(x, matches!(id, ROWSUMS | ROWMEANS));
            }
            count += 1;
        }
        out.push(pack(totals.map(|total| total.finish(mean, count))));
    }
    Ok(out)
}

/// A finite binary64 rectangle needs neither missing counters nor
/// extended accumulators. Read each input column contiguously while
/// preserving the addition order of every output element.
fn finite_margins(
    heap: &Heap,
    id: PrimitiveId,
    (rows, cols): (usize, usize),
    data: &[f64],
) -> Result<Vec<f64>, EvalError> {
    let by_row = matches!(id, ROWSUMS | ROWMEANS);
    let len = if by_row { rows } else { cols };
    heap.check_allocation(len, size_of::<f64>())?;
    let mut out = vec![0.0; len];
    // Interleave independent column totals to hide the latency of each
    // addition without reassociating the terms in a single column.
    let mut done = 0;
    if !by_row {
        for sums in out.as_chunks_mut::<4>().0 {
            heap.check_numerical_limits()?;
            let panel = &data[done * rows..(done + 4) * rows];
            let (ab, cd) = panel.split_at(rows * 2);
            let (a, b) = ab.split_at(rows);
            let (c, d) = cd.split_at(rows);
            let mut acc = [0.; 4];
            for first in (0..rows).step_by(4096) {
                if first != 0 {
                    heap.check_numerical_limits()?;
                }
                for i in first..rows.min(first + 4096) {
                    acc[0] += a[i];
                    acc[1] += b[i];
                    acc[2] += c[i];
                    acc[3] += d[i];
                }
            }
            sums.copy_from_slice(&acc);
            done += 4;
        }
    }
    for (j, column) in data.chunks_exact(rows).enumerate().skip(done) {
        for (block, values) in column.chunks(4096).enumerate() {
            if block != 0 || j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            if by_row {
                for (sum, &v) in out[block * 4096..].iter_mut().zip(values) {
                    *sum += v;
                }
            } else {
                for &v in values {
                    out[j] += v;
                }
            }
        }
    }
    if matches!(id, ROWMEANS | COLMEANS) {
        let count = if by_row { cols } else { rows };
        for value in &mut out {
            *value /= count as f64;
        }
    }
    Ok(out)
}

pub(super) fn colsums_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    // Avoid expanding a compact sequence: a .rowSums/.colSums call may
    // request just a short prefix of a much longer vector.
    let mut values = raw_args(heap, args);
    for (i, value) in values.iter_mut().enumerate() {
        if *value == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {} is empty", i + 1)).into());
        }
        let evaluated = eval(heap, interner, *value, caller_env)?;
        *value = roots.protect(force_if_promise(heap, interner, evaluated)?);
    }
    let &[x, n, p, na_rm] = values.as_slice() else {
        let name = match id {
            COLSUMS => "colSums",
            COLMEANS => "colMeans",
            ROWSUMS => "rowSums",
            _ => "rowMeans",
        };
        let count = values.len();
        let plural = if count == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{count} argument{plural} passed to .Internal({name}) which requires 4"
        ))
        .into());
    };
    let n = coercion::vector_size(heap, interner, n, caller_env)?;
    let p = coercion::vector_size(heap, interner, p, caller_env)?;
    if n < 0 {
        return Err(EvalError::TypeError("invalid 'n' argument").into());
    }
    if p < 0 {
        return Err(EvalError::TypeError("invalid 'p' argument").into());
    }
    let na_rm = match coercion::scalar_as_logical(heap, interner, na_rm) {
        NA_INTEGER => return Err(EvalError::TypeError("invalid 'na.rm' argument").into()),
        v => v != 0,
    };
    let invalid = EvalError::TypeError("'x' must be numeric or complex");
    let Some(object) = heap.object(x) else {
        return Err(invalid.into());
    };
    match object {
        RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_) | RObject::Complex(_) => {}
        RObject::Altrep(provider) if provider.logical_type() != AltrepLogicalType::Unknown => {}
        _ => return Err(invalid.into()),
    }
    let len = vector_len(object).unwrap_or(0);
    if n.checked_mul(p).is_none_or(|size| size as u64 > len as u64) {
        return Err(EvalError::TypeError("'x' is too short").into());
    }
    let shape = (
        usize::try_from(n).map_err(|_| EvalError::TypeError("allocation is too large"))?,
        usize::try_from(p).map_err(|_| EvalError::TypeError("allocation is too large"))?,
    );
    let result = if !USE_EXTENDED
        && let RObject::Real(items) = object
        && shape.0 > 0
        && shape.1 > 0
        && let data = &items[..shape.0 * shape.1]
        // A nonfinite input always propagates to a nonfinite sum. Check
        // the smaller result, then redo exceptional reductions below for
        // na.rm, overflow and the exact NA vs NaN payload rules.
        && let sums = finite_margins(heap, id, shape, data)?
        && sums.iter().all(|v| v.is_finite())
    {
        RObject::Real(sums)
    } else if let RObject::Complex(items) = object {
        RObject::Complex(reduce(
            heap,
            id,
            shape,
            na_rm,
            |i| items.get(i).map(|z| [z.r, z.i]),
            |[r, i]| RComplex { r, i },
        )?)
    } else {
        let read = |i| {
            real_elt(object, i)
                .or_else(|| {
                    int_elt(object, i).map(|v| {
                        if v == NA_INTEGER {
                            f64::from_bits(NA_REAL_BITS)
                        } else {
                            f64::from(v)
                        }
                    })
                })
                .map(|x| [x])
        };
        RObject::Real(reduce(heap, id, shape, na_rm, read, |[x]| x)?)
    };
    Ok(heap.alloc(result))
}
