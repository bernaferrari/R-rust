//! Symmetric tridiagonal and general Schur eigenvalue solvers.

mod general;
mod symmetric;
pub(crate) use symmetric::reflector as real_reflector;
pub use symmetric::solve as symmetric_eigen;

use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_args, logical_or_na, named_list, reals_of_value};

pub fn eigen_general_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    let only_values = logical_or_na(heap, operands[1]).unwrap_or(false);
    let dims: Vec<usize> =
        match get_attrib(heap, interner, x, "dim").and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.iter().map(|e| (*e).max(0) as usize).collect()),
            Some(RObject::Real(v)) => Some(v.iter().map(|e| (*e).max(0.0) as usize).collect()),
            _ => None,
        }) {
            Some(v) => v,
            None => return Err(EvalError::Condition("matrix argument expected".to_string()).into()),
        };
    if dims.len() != 2 || dims[0] != dims[1] {
        return Err(EvalError::Condition("non-square matrix in 'eigen'".to_string()).into());
    }
    let n = dims[0];
    if n == 0 {
        return Err(EvalError::Condition("0 x 0 matrix".to_string()).into());
    }
    let Some(size) = n.checked_mul(n) else {
        return Err(EvalError::Condition("allocation is too large".to_string()).into());
    };
    let invalid_size = || EvalError::Condition("non-square matrix in 'eigen'".to_string());
    let invalid_entry = || EvalError::Condition("infinite or missing values in 'x'".to_string());
    // Account for the input copy and complex Schur workspace before
    // handing a potentially large matrix to the external solver.
    crate::qr::admit_alloc(
        heap,
        size.saturating_mul(if only_values { 2 } else { 5 }),
        16,
    )?;
    if let Some(RObject::Complex(data)) = heap.object(x) {
        if data.len() != size {
            return Err(invalid_size().into());
        }
        if data.iter().any(|z| !z.r.is_finite() || !z.i.is_finite()) {
            return Err(invalid_entry().into());
        }
        let a = faer::Mat::from_fn(n, n, |i, j| {
            let z = data[i + j * n];
            faer::c64::new(z.r, z.i)
        });
        return decompose(heap, interner, a, only_values, true);
    }
    let mut data = reals_of_value(heap, x)?;
    if data.len() != size {
        return Err(invalid_size().into());
    }
    if data.iter().any(|v| !v.is_finite()) {
        return Err(invalid_entry().into());
    }
    // DHSEQR selects its unblocked real double-shift kernel below
    // this crossover. Eigenvector requests still require the full
    // Schur vectors and back substitution supplied by faer.
    if only_values && n <= general::CROSSOVER {
        let values = general::solve(&mut data, n, || heap.check_numerical_limits())?
            .ok_or_else(|| EvalError::Condition("eigen decomposition failed".to_string()))?;
        drop(data);
        return assemble(heap, interner, values, Vec::new(), false);
    }
    let a = faer::Mat::from_fn(n, n, |i, j| data[i + j * n]);
    decompose(heap, interner, a, only_values, false)
}

fn decompose<T: faer::traits::ComplexField<Real = f64>>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    a: faer::Mat<T>,
    only_values: bool,
    complex_input: bool,
) -> EvalResult {
    let n = a.nrows();
    let evd_err = || EvalError::Condition("eigen decomposition failed".to_string());
    let mut values: Vec<(f64, f64)> = Vec::new();
    let mut vectors: Vec<Vec<(f64, f64)>> = Vec::new();
    values
        .try_reserve_exact(n)
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    if only_values {
        let vals = a
            .eigenvalues()
            .map_err(|_| -> RSignal { evd_err().into() })?;
        for z in &vals {
            values.push((z.re, z.im));
        }
    } else {
        let ed = a.eigen().map_err(|_| -> RSignal { evd_err().into() })?;
        let s = ed.S();
        let u = ed.U();
        vectors.try_reserve_exact(n).map_err(|_| -> RSignal {
            EvalError::Condition("allocation is too large".to_string()).into()
        })?;
        for j in 0..n {
            values.push((s[j].re, s[j].im));
            // Unit-length normalization exactly as GNU's eigenvector
            // discipline arranges.
            let mut col: Vec<(f64, f64)> = Vec::with_capacity(n);
            let mut norm = 0.0f64;
            for i in 0..n {
                let z = u[(i, j)];
                col.push((z.re, z.im));
                norm += z.re * z.re + z.im * z.im;
            }
            let norm = norm.sqrt();
            if norm > 0.0 {
                for z in col.iter_mut() {
                    z.0 /= norm;
                    z.1 /= norm;
                }
            }
            vectors.push(col);
        }
    }
    assemble(heap, interner, values, vectors, complex_input)
}

fn assemble(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: Vec<(f64, f64)>,
    vectors: Vec<Vec<(f64, f64)>>,
    complex_input: bool,
) -> EvalResult {
    let n = values.len();
    let only_values = vectors.is_empty();
    // Sort by decreasing modulus. Real conjugate pairs have a positive
    // imaginary member first. For complex inputs preserve the solver's ties.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&ia, &ib| {
        let (ra, ima) = values[ia];
        let (rb, imb) = values[ib];
        let ma = ra.hypot(ima);
        let mb = rb.hypot(imb);
        mb.partial_cmp(&ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                if complex_input {
                    std::cmp::Ordering::Equal
                } else {
                    imb.total_cmp(&ima)
                }
            })
    });
    let sorted_values: Vec<(f64, f64)> = order.iter().map(|&i| values[i]).collect();
    let sorted_vectors: Vec<Vec<(f64, f64)>> = if only_values {
        Vec::new()
    } else {
        order.iter().map(|&i| vectors[i].clone()).collect()
    };
    // GNU's complex lattice exactly — one escaping imaginary part makes
    // the whole answer complex.
    let is_complex = complex_input
        || sorted_values
            .iter()
            .any(|&(re, im)| im.abs() > 10.0 * f64::EPSILON * re.abs());
    let values_id = if is_complex {
        let vals: Vec<r_core::object::RComplex> = sorted_values
            .iter()
            .map(|&(re, im)| r_core::object::RComplex { r: re, i: im })
            .collect();
        heap.alloc(RObject::Complex(vals))
    } else {
        let vals: Vec<f64> = sorted_values.iter().map(|&(re, _)| re).collect();
        heap.alloc(RObject::Real(vals))
    };
    let vectors_id = if only_values {
        ValueId::NIL
    } else {
        // Complex phase normalization exactly as meaningful comparisons
        // arrange — the dominant component riding the real axis; real
        // eigenvectors keep their arbitrary sign.
        let normalized: Vec<Vec<(f64, f64)>> = sorted_vectors
            .iter()
            .map(|col| {
                if is_complex {
                    let (mut br, mut bi, mut bm) = (0.0, 0.0, -1.0f64);
                    for &(re, im) in col {
                        let m = re.hypot(im);
                        if m > bm {
                            bm = m;
                            br = re;
                            bi = im;
                        }
                    }
                    if bm > 0.0 {
                        let fr = br / bm;
                        let fi = -bi / bm;
                        col.iter()
                            .map(|&(re, im)| (re * fr - im * fi, re * fi + im * fr))
                            .collect()
                    } else {
                        col.clone()
                    }
                } else {
                    col.clone()
                }
            })
            .collect();
        let matrix_id = if is_complex {
            let mut flat: Vec<r_core::object::RComplex> = Vec::with_capacity(n * n);
            for col in &normalized {
                for &(re, im) in col {
                    flat.push(r_core::object::RComplex { r: re, i: im });
                }
            }
            heap.alloc(RObject::Complex(flat))
        } else {
            let mut flat: Vec<f64> = Vec::with_capacity(n * n);
            for col in &normalized {
                for &(re, _) in col {
                    flat.push(re);
                }
            }
            heap.alloc(RObject::Real(flat))
        };
        let dim_id = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
        copy_with_attrib(heap, interner, matrix_id, "dim", dim_id).map_err(RSignal::from)?
    };
    named_list(
        heap,
        interner,
        vec![("values", values_id), ("vectors", vectors_id)],
    )
}
