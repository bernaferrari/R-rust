//! Native rWishart sampling exactly as GNU's stats/rWishart.c arranges.

use faer::linalg::matmul::matmul;
use faer::mat::{MatMut, MatRef};
use faer::{Accum, Par};
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, reals_of_value};

use crate::random::{import_random_seed, sync_random_seed};

fn scalar_real(heap: &Heap, value: ValueId) -> Result<f64, RSignal> {
    Ok(reals_of_value(heap, value)?
        .first()
        .copied()
        .unwrap_or(f64::NAN))
}

/// `.Call(C_rWishart, n, df, Sigma)` over already-evaluated operands.
pub fn native(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    if values.len() != 3 {
        return Err(EvalError::TypeError("rWishart expects 3 arguments").into());
    }
    let mut n = scalar_real(heap, values[0])? as i32;
    let nu = scalar_real(heap, values[1])?;
    if n <= 0 {
        n = 1;
    }

    let dims = match get_attrib(heap, interner, values[2], "dim")
        .and_then(|dim| match heap.object(dim) {
            Some(RObject::Integer(values)) if values.len() == 2 => {
                Some((values[0].max(0) as usize, values[1].max(0) as usize))
            }
            _ => None,
        }) {
        Some(dims) => dims,
        None => {
            return Err(EvalError::Condition(
                "'scal' must be a square, real matrix".to_string(),
            )
            .into());
        }
    };
    let sigma = match heap.object(values[2]) {
        Some(RObject::Real(values)) => values.clone(),
        _ => {
            return Err(EvalError::Condition(
                "'scal' must be a square, real matrix".to_string(),
            )
            .into());
        }
    };
    let p = dims.0;
    if dims.0 != dims.1 {
        return Err(EvalError::Condition(
            "'scal' must be a square, real matrix".to_string(),
        )
        .into());
    }
    if p == 0 || !(nu.is_finite() && nu >= p as f64) {
        return Err(EvalError::Condition(
            "inconsistent degrees of freedom and dimension".to_string(),
        )
        .into());
    }
    let psqr = p.checked_mul(p).ok_or_else(|| {
        RSignal::Error(EvalError::Condition("rWishart dimension overflow".to_string()))
    })?;
    let total = psqr.checked_mul(n as usize).ok_or_else(|| {
        RSignal::Error(EvalError::Condition("rWishart allocation overflow".to_string()))
    })?;
    heap.check_allocation(total, size_of::<f64>())?;

    // LAPACK dpotrf('U'): upper R with R'R = Sigma. The triangular factor
    // is the right-hand factor in GNU's dtrmm call below.
    let mut scale = sigma;
    for i in 0..p {
        for j in i..p {
            let mut sum = scale[i + j * p];
            for k in 0..i {
                sum -= scale[k + i * p] * scale[k + j * p];
            }
            if i == j {
                if !(sum.is_finite() && sum > 0.0) {
                    return Err(EvalError::Condition(
                        "'scal' matrix is not positive-definite".to_string(),
                    )
                    .into());
                }
                scale[i + j * p] = sum.sqrt();
            } else {
                scale[i + j * p] = sum / scale[i + i * p];
            }
        }
    }
    for j in 0..p {
        for i in j + 1..p {
            scale[i + j * p] = 0.0;
        }
    }

    import_random_seed(heap, interner, caller_env)?;
    let mut out = vec![0.0; total];
    let scale_ref = MatRef::from_column_major_slice(&scale, p, p);
    for sample in 0..n as usize {
        let mut z = vec![0.0; psqr];
        {
            let rng = &mut heap.rng;
            let mut unif = move || rng.unif();
            for j in 0..p {
                z[j * (p + 1)] = r_math::dist::chisq::rchisq_inner(
                    &mut unif,
                    &mut heap.math,
                    nu - j as f64,
                )
                .sqrt();
                for i in 0..j {
                    z[i + j * p] = r_math::dist::normal::norm_rand(&mut unif);
                }
            }
        }

        // tmp = Z %*% scale through the optimized faer BLAS lattice.
        let z_ref = MatRef::from_column_major_slice(&z, p, p);
        let mut a = vec![0.0; psqr];
        {
            let mut a_mut = MatMut::from_column_major_slice_mut(&mut a, p, p);
            matmul(&mut a_mut, Accum::Replace, z_ref, scale_ref, 1.0, Par::Seq);
        }

        // dsyrk('U', 'T'): crossprod(tmp). Keep the full matrix, mirroring
        // the upper triangle exactly as GNU's explicit fill arranges.
        let a_ref = MatRef::from_column_major_slice(&a, p, p);
        let offset = sample * psqr;
        let mut c = vec![0.0; psqr];
        {
            let mut c_mut = MatMut::from_column_major_slice_mut(&mut c, p, p);
            matmul(
                &mut c_mut,
                Accum::Replace,
                a_ref.transpose(),
                a_ref,
                1.0,
                Par::Seq,
            );
        }
        for j in 0..p {
            for i in 0..p {
                let value = if i <= j { c[i + j * p] } else { c[j + i * p] };
                out[offset + i + j * p] = value;
            }
        }
    }
    sync_random_seed(heap, interner, caller_env);

    let result = heap.alloc(RObject::Real(out));
    let dim = heap.alloc(RObject::Integer(vec![p as i32, p as i32, n]));
    copy_with_attrib(heap, interner, result, "dim", dim).map_err(RSignal::from)
}
