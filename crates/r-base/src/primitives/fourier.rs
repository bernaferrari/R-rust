//! Session-bound FFT adapters. The transform owns one interleaved copy,
//! plus either its reusable scratch arrays or the R output vector.
use super::*;
use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};
use r_stats::fftc::{FftError, Layout, Plan};

fn failure(error: FftError) -> EvalError {
    EvalError::TypeError(match error {
        FftError::Factorization => "fft factorization error",
        FftError::Allocation => "memory limit exceeded",
        FftError::Interrupted => "operation cancelled",
    })
}

fn buffer<T>(len: usize) -> Result<Vec<T>, EvalError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| failure(FftError::Allocation))?;
    Ok(out)
}

fn numeric_len(heap: &Heap, id: ValueId) -> Result<usize, EvalError> {
    match heap.object(id) {
        Some(
            obj @ (RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::Altrep(_)),
        ) => r_core::altrep::vector_len(obj).ok_or(EvalError::TypeError("non-numeric argument")),
        _ => Err(EvalError::TypeError("non-numeric argument")),
    }
}

fn component(obj: &RObject, i: usize) -> Result<f64, EvalError> {
    r_core::altrep::real_elt(obj, i)
        .or_else(|| {
            r_core::altrep::int_elt(obj, i).map(|v| {
                if v == NA_INTEGER {
                    f64::from_bits(NA_REAL_BITS)
                } else {
                    v as f64
                }
            })
        })
        .ok_or(EvalError::TypeError("non-numeric argument"))
}

fn transform(
    heap: &mut Heap,
    source: ValueId,
    imaginary: Option<ValueId>,
    layout: Layout<'_>,
    inverse: bool,
) -> EvalResult {
    heap.check_numerical_limits()?;
    let mut len = numeric_len(heap, source)?;
    if let Some(id) = imaginary {
        len = len.min(numeric_len(heap, id)?);
    }
    let bytes = len
        .checked_mul(size_of::<RComplex>())
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    let data_charge = heap.reserve_workspace(bytes)?;
    let plan = Plan::new(layout, len).map_err(failure)?;
    // Reject an impossible peak before converting even a compact input.
    heap.check_allocation(bytes.max(plan.workspace_bytes().map_err(failure)?), 1)?;
    let mut data = buffer::<[f64; 2]>(len)?;
    let obj = heap
        .object(source)
        .ok_or(EvalError::TypeError("non-numeric argument"))?;
    let im = imaginary.and_then(|id| heap.object(id));
    if let (RObject::Real(values), None) = (obj, im) {
        for chunk in values.chunks(16384) {
            heap.check_numerical_limits()?;
            data.extend(chunk.iter().map(|&v| [v, 0.]));
        }
    } else {
        for i in 0..len {
            if i.is_multiple_of(16384) {
                heap.check_numerical_limits()?;
            }
            if let RObject::Complex(z) = obj {
                data.push([z[i].r, z[i].i]);
            } else {
                data.push([
                    component(obj, i)?,
                    match im {
                        Some(v) => component(v, i)?,
                        None => 0.,
                    },
                ]);
            }
        }
    }
    let mut data = data.into_flattened();
    {
        let _scratch = heap.reserve_workspace(plan.workspace_bytes().map_err(failure)?)?;
        if let Err(error) =
            plan.execute(&mut data, inverse, || heap.check_numerical_limits().is_ok())
        {
            heap.check_numerical_limits()?;
            return Err(failure(error).into());
        }
    }
    let output_charge = heap.reserve_workspace(bytes)?;
    let mut values = buffer(len)?;
    for chunk in data.as_chunks::<2>().0.chunks(16384) {
        heap.check_numerical_limits()?;
        values.extend(chunk.iter().map(|z| RComplex { r: z[0], i: z[1] }));
    }
    drop(data);
    drop(data_charge);
    drop(output_charge);
    let out = heap.alloc(RObject::Complex(values));
    if imaginary.is_none() {
        copy_shallow_attributes(heap, source, out);
    }
    Ok(out)
}

fn inverse(heap: &Heap, id: ValueId) -> bool {
    first_as_logical(heap, id).is_some_and(|x| x != NA_INTEGER && x != 0)
}

fn fft(heap: &mut Heap, interner: &SymbolInterner, source: ValueId, backwards: bool) -> EvalResult {
    let dim = get_attrib(heap, interner, source, "dim");
    let Some(RObject::Integer(dims)) = dim.and_then(|id| heap.object(id)) else {
        return transform(heap, source, None, Layout::Vector, backwards);
    };
    let count = dims.len();
    let _charge = heap.reserve_workspace(count.saturating_mul(size_of::<usize>()))?;
    let mut extents = buffer(count)?;
    if let Some(RObject::Integer(dims)) = dim.and_then(|id| heap.object(id)) {
        for &n in dims {
            extents.push(usize::try_from(n).map_err(|_| failure(FftError::Factorization))?);
        }
    }
    transform(heap, source, None, Layout::Array(&extents), backwards)
}

pub(super) fn fft_native_adapter(
    heap: &mut Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[source, flag] = values else {
        return Err(EvalError::TypeError("fft expects 2 arguments").into());
    };
    fft(heap, interner, source, inverse(heap, flag))
}

pub(super) fn mvfft_native_adapter(
    heap: &mut Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[source, flag] = values else {
        return Err(EvalError::TypeError("mvfft expects 2 arguments").into());
    };
    let (rows, columns) = matrix_rows_cols(heap, interner, source).ok_or(EvalError::TypeError(
        "vector-valued (multivariate) series required",
    ))?;
    transform(
        heap,
        source,
        None,
        Layout::Columns { rows, columns },
        inverse(heap, flag),
    )
}

/// The historical primitive is also reachable without the stats wrapper.
pub fn fft_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let n = raw_args(heap, args).len();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, n, &roots)?;
    let first_inverse = pairlist_parts(heap, args).is_some_and(|(_, _, tag)| {
        matches!(
            heap.object(tag),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "inverse"
        )
    });
    let source = values
        .get(usize::from(first_inverse))
        .copied()
        .ok_or(EvalError::TypeError("non-numeric argument to fft"))?;
    let backwards = values
        .get(usize::from(!first_inverse))
        .is_some_and(|&id| inverse(heap, id));
    fft(heap, interner, source, backwards)
}

pub fn fft_c_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    transform(
        heap,
        args[0],
        Some(args[1]),
        Layout::Vector,
        inverse(heap, args[2]),
    )
}
