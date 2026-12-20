//! stats/src/distance.c. The packed vector always omits the diagonal,
//! regardless of the display flags supplied by stats::dist.
use super::*;
use r_math::special::mlutils::R_pow;

#[derive(Clone, Copy)]
enum Metric {
    Euclidean,
    Maximum,
    Manhattan,
    Canberra,
    Binary,
    Minkowski(f64),
}

impl Metric {
    fn new(method: i32, p: f64) -> Result<Self, EvalError> {
        match method {
            1 => Ok(Self::Euclidean),
            2 => Ok(Self::Maximum),
            3 => Ok(Self::Manhattan),
            4 => Ok(Self::Canberra),
            5 => Ok(Self::Binary),
            6 if p.is_finite() && p > 0.0 => Ok(Self::Minkowski(p)),
            6 => Err(EvalError::Condition("distance(): invalid p".into())),
            _ => Err(EvalError::Condition("distance(): invalid distance".into())),
        }
    }

    // Return one warning per non-finite binary pair. Signal them after
    // releasing the borrowed matrix, before moving on to the next pair.
    fn pair(
        self,
        heap: &Heap,
        x: &[f64],
        rows: usize,
        i: usize,
        j: usize,
    ) -> Result<(f64, usize), EvalError> {
        let mut sum: f64 = 0.0;
        let mut count = 0usize;
        let mut finite_pairs = 0usize;
        let mut warnings = 0usize;
        let columns = x.len() / rows;
        for (k, col) in x.chunks_exact(rows).enumerate() {
            if k != 0 && k.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let (a, b) = (col[i], col[j]);
            if a.is_nan() || b.is_nan() {
                continue;
            }
            if matches!(self, Self::Binary) {
                if !a.is_finite() || !b.is_finite() {
                    warnings += 1;
                } else {
                    finite_pairs += 1;
                    if a != 0.0 || b != 0.0 {
                        count += 1;
                        if a == 0.0 || b == 0.0 {
                            sum += 1.0;
                        }
                    }
                }
                continue;
            }
            let diff = (a - b).abs();
            if diff.is_nan() {
                continue;
            }
            // Each accumulator is a double, even when R's sum() uses
            // long double. The reference arm64 compiler contracts x*x+s.
            match self {
                Self::Euclidean => sum = r_stats::matrix_madd(diff, diff, sum),
                Self::Maximum => sum = sum.max(diff),
                Self::Manhattan => sum += diff,
                Self::Canberra => {
                    let scale = a.abs() + b.abs();
                    if scale <= f64::MIN_POSITIVE && diff <= f64::MIN_POSITIVE {
                        continue;
                    }
                    sum += if diff.is_infinite() && diff == scale {
                        1.0
                    } else {
                        diff / scale
                    };
                }
                Self::Minkowski(p) => sum += R_pow(diff, p),
                Self::Binary => unreachable!(),
            }
            count += 1;
        }
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let distance = match self {
            Self::Binary if finite_pairs == 0 => na,
            Self::Binary if count == 0 => 0.0,
            Self::Binary => sum / count as f64,
            _ if count == 0 => na,
            Self::Maximum => sum,
            _ => {
                if count != columns {
                    sum /= count as f64 / columns as f64;
                }
                match self {
                    Self::Euclidean => sum.sqrt(),
                    Self::Minkowski(p) => R_pow(sum, 1.0 / p),
                    _ => sum,
                }
            }
        };
        Ok((distance, warnings))
    }
}

// Read each column contiguously while accumulating the same sequence of
// squared differences for each pair. Missing coordinates need Metric::pair's
// per-pair scaling, so only use this loop for complete finite matrices.
fn finite_euclidean(heap: &Heap, x: &[f64], rows: usize, out: &mut [f64]) -> Result<(), EvalError> {
    let mut offset = 0;
    for j in 0..rows - 1 {
        let end = offset + rows - j - 1;
        let sums = &mut out[offset..end];
        for (k, col) in x.chunks_exact(rows).enumerate() {
            if k.is_multiple_of(256) {
                heap.check_numerical_limits()?;
            }
            let origin = col[j];
            for (sum, &value) in sums.iter_mut().zip(&col[j + 1..]) {
                let d = value - origin;
                *sum = r_stats::matrix_madd(d, d, *sum);
            }
        }
        for sum in sums {
            *sum = sum.sqrt();
        }
        offset = end;
    }
    Ok(())
}

fn with_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    attrs: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if attrs == ValueId::NIL {
        return Ok(result);
    }
    let names = r_core::attrib::attrib_names(heap, interner, attrs);
    // The ordinary dist metadata needs no shape changes. Install it on
    // the fresh result without duplicating a quadratic vector per field.
    // Direct .Call clients can also supply attributes requiring validation.
    if let Some(RObject::List(items)) = heap.object(attrs)
        && names.len() == items.len()
        && names.iter().zip(items).all(|(name, &id)| match name.as_str() {
            "Size" | "Labels" | "Diag" | "Upper" | "method" | "p" | "call" => true,
            "class" => matches!(heap.object(id), Some(RObject::String(v)) if v.len() == 1 && interner.string_text(v[0]) == "dist"),
            _ => false,
        })
    {
        let items = items.clone();
        for (name, item) in names.iter().zip(items) {
            arithmetic::install_attribute_in_place(heap, interner, result, name, item);
        }
        return Ok(result);
    }
    let args = value_pairlist(heap, &[result, attrs]);
    attributes_assign_primitive(heap, interner, args, caller_env)
}

// GNU asInteger/asReal inspect one atomic element. In particular, a
// malformed second element must not cause a coercion warning.
fn first_argument(heap: &mut Heap, id: ValueId) -> EvalResult {
    if matches!(
        heap.object(id),
        Some(RObject::List(_) | RObject::Expression(_) | RObject::Language { .. })
    ) {
        return Ok(ValueId::NIL);
    }
    let id = r_core::prim::materialize_operand(heap, id)?;
    if vector_length(heap, id).is_some_and(|n| n > 1) {
        subset::extract_element_at(heap, id, 0)
    } else {
        Ok(id)
    }
}

pub(in crate::primitives) fn cdist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[input, method, attrs, p] = values else {
        return Err(incorrect_foreign_count("Cdist", values.len(), 4));
    };
    let roots = heap.eval.eval_roots.frame();
    let x = roots.protect(r_core::prim::materialize_operand(heap, input)?);
    let invalid = || EvalError::TypeError("invalid distance matrix dimensions");
    let len = vector_length(heap, x).ok_or_else(invalid)?;
    let (rows, plane) = if let Some(dim) = get_attrib(heap, interner, x, "dim") {
        let Some(RObject::Integer(dims)) = heap.object(dim) else {
            return Err(invalid().into());
        };
        let &[nr, ..] = dims.as_slice() else {
            return Err(invalid().into());
        };
        let rows = usize::try_from(nr).map_err(|_| invalid())?;
        let cols = usize::try_from(dims.get(1).copied().unwrap_or(1)).map_err(|_| invalid())?;
        let plane = rows.checked_mul(cols).ok_or_else(invalid)?;
        if plane > len {
            return Err(invalid().into());
        }
        (rows, plane)
    } else {
        (len, len)
    };
    let method = roots.protect(first_argument(heap, method)?);
    let method = coercion::coerce_integer(heap, interner, method, caller_env)?;
    let method = first_as_integer(heap, method);
    let p = roots.protect(first_argument(heap, p)?);
    if matches!(heap.object(p), Some(RObject::Raw(v)) if !v.is_empty()) {
        return Err(EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into());
    }
    let exponent = coercion::coerce_double(heap, interner, p, Some(caller_env))?;
    let p = scalar_numeric_value(heap, exponent);
    let cells = rows
        .checked_mul(rows.saturating_sub(1))
        .ok_or_else(invalid)?
        / 2;
    let data = if matches!(heap.object(x), Some(RObject::Real(_))) {
        x
    } else {
        heap.check_allocation(len, size_of::<f64>())?;
        roots.protect(coercion::coerce_double(
            heap,
            interner,
            x,
            Some(caller_env),
        )?)
    };
    if !matches!(heap.object(data), Some(RObject::Real(v)) if v.len() == len) {
        return Err(invalid().into());
    }
    let metric = Metric::new(method, p)?;
    heap.check_allocation(cells, size_of::<f64>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(cells)
        .map_err(|_| EvalError::TypeError("cannot allocate distance vector"))?;
    if matches!(metric, Metric::Euclidean)
        && rows > 1
        && plane > 0
        && let Some(RObject::Real(v)) = heap.object(data)
        && v[..plane].iter().all(|x| x.is_finite())
    {
        out.resize(cells, 0.0);
        finite_euclidean(heap, &v[..plane], rows, &mut out)?;
    } else {
        for j in 0..rows {
            heap.check_numerical_limits()?;
            for i in j + 1..rows {
                if i.is_multiple_of(1024) {
                    heap.check_numerical_limits()?;
                }
                let Some(RObject::Real(x)) = heap.object(data) else {
                    return Err(invalid().into());
                };
                let matrix = x.get(..plane).ok_or_else(invalid)?;
                let (value, warnings) = metric.pair(heap, matrix, rows, i, j)?;
                for _ in 0..warnings {
                    signal_warning(
                        heap,
                        interner,
                        "treating non-finite values as NA",
                        caller_env,
                    )?;
                }
                out.push(value);
            }
        }
    }
    let result = roots.protect(heap.alloc(RObject::Real(out)));
    with_attributes(heap, interner, result, attrs, caller_env)
}
