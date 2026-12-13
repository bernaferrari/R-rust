//! Base `.F_*` Fortran routines (GNU `src/main/registration.c`, `FDEF`).

use super::*;
use r_stats::qr::{LinpackJob, LinpackQr, LinpackWork, linpack_factor};

pub(super) fn dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    if symbol == "dtrco" {
        return estimate(heap, interner, tagged, values);
    }
    let expected = match symbol {
        "dqrdc2" => 9,
        "dqrcf" => 8,
        "dqrqty" | "dqrqy" | "dqrrsd" | "dqrxb" => 7,
        _ => return Err(EvalError::TypeError("unknown base Fortran routine").into()),
    };
    if values.len() != expected {
        return Err(incorrect_foreign_count(symbol, values.len(), expected));
    }
    heap.check_numerical_limits()?;
    // Check the aggregate copied storage before cloning any caller buffer.
    // Read-only packed factors and auxiliaries are borrowed on application.
    let copied: &[usize] = match symbol {
        "dqrdc2" => &[0, 5, 6, 7, 8],
        "dqrcf" => &[4, 6, 7],
        _ => &[4, 6],
    };
    let bytes = copied.iter().try_fold(0usize, |total, &i| {
        let bytes = match heap.object(values[i]) {
            Some(RObject::Real(v)) => std::mem::size_of_val(v.as_slice()),
            Some(RObject::Integer(v)) => std::mem::size_of_val(v.as_slice()),
            _ => return Err(foreign_type_error(symbol, i, "a numeric vector")),
        };
        Ok(total.saturating_add(bytes))
    })?;
    heap.check_allocation(bytes, 1)?;
    let dimension = |i: usize| {
        let Some(RObject::Integer(v)) = heap.object(values[i]) else {
            return Err(foreign_type_error(symbol, i, "an integer vector"));
        };
        require_foreign_length(symbol, i, v.len(), 1)?;
        usize::try_from(v[0]).map_err(|_| foreign_type_error(symbol, i, "a nonnegative dimension"))
    };
    let real = |i: usize| match heap.object(values[i]) {
        Some(RObject::Real(v)) => Ok(v.as_slice()),
        _ => Err(foreign_type_error(symbol, i, "a double vector")),
    };

    let roots = heap.eval.eval_roots.frame();
    if symbol == "dqrdc2" {
        let (ldx, n, p) = (dimension(1)?, dimension(2)?, dimension(3)?);
        let tol = real(4)?;
        require_foreign_length(symbol, 4, tol.len(), 1)?;
        let mut x = real(0)?.to_vec();
        let mut rank = foreign_integer_arg(heap, values, 5, symbol)?;
        require_foreign_length(symbol, 5, rank.len(), 1)?;
        let mut aux = real(6)?.to_vec();
        let mut pivot = foreign_integer_arg(heap, values, 7, symbol)?;
        let mut work = real(8)?.to_vec();
        rank[0] = linpack_factor(
            &mut x,
            ldx,
            n,
            p,
            tol[0],
            LinpackWork {
                aux: &mut aux,
                pivot: &mut pivot,
                work: &mut work,
            },
        )?;
        let updates = [
            (0, roots.protect(real_copyback(heap, values[0], x))),
            (5, roots.protect(integer_copyback(heap, values[5], rank))),
            (6, roots.protect(real_copyback(heap, values[6], aux))),
            (7, roots.protect(integer_copyback(heap, values[7], pivot))),
            (8, roots.protect(real_copyback(heap, values[8], work))),
        ];
        return foreign_copyback_result(heap, interner, tagged, values, &updates);
    }
    let job = match symbol {
        "dqrqy" => LinpackJob::Qy,
        "dqrqty" => LinpackJob::Qty,
        "dqrcf" => LinpackJob::Coefficients,
        "dqrrsd" => LinpackJob::Residuals,
        "dqrxb" => LinpackJob::Fitted,
        _ => return Err(EvalError::TypeError("unknown QR job").into()),
    };
    let qr = LinpackQr {
        packed: real(0)?,
        n: dimension(1)?,
        k: dimension(2)?,
        aux: real(3)?,
    };
    let mut y = real(4)?.to_vec();
    let ny = dimension(5)?;
    let mut result = real(6)?.to_vec();
    let info = if job == LinpackJob::Coefficients {
        let v = foreign_integer_arg(heap, values, 7, symbol)?;
        require_foreign_length(symbol, 7, v.len(), 1)?;
        Some(v)
    } else {
        None
    };
    let status = qr.apply(heap, job, ny, &mut y, &mut result)?;
    let mut updates = vec![(6, roots.protect(real_copyback(heap, values[6], result)))];
    if !matches!(job, LinpackJob::Qy | LinpackJob::Qty) {
        updates.push((4, roots.protect(real_copyback(heap, values[4], y))));
    }
    if let Some(mut data) = info {
        if let Some(code) = status {
            data[0] = code;
        }
        updates.push((7, roots.protect(integer_copyback(heap, values[7], data))));
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

/// `.Fortran(.F_dtrco, t, ldt, n, rcond, z, job)` (`src/appl/dtrco.f`).
fn estimate(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "dtrco";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let Some(RObject::Real(t)) = heap.object(values[0]) else {
        return Err(foreign_type_error(SYMBOL, 0, "a double vector"));
    };
    let ldt = foreign_scalar_integer(heap, values, 1, SYMBOL)?;
    let n = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    let mut output = foreign_real_arg(heap, values, 3, SYMBOL)?;
    require_foreign_length(SYMBOL, 3, output.len(), 1)?;
    let mut z = foreign_real_arg(heap, values, 4, SYMBOL)?;
    let job = foreign_scalar_integer(heap, values, 5, SYMBOL)?;
    if ldt < 0 || n < 0 || n > ldt {
        return Err(EvalError::Condition("invalid dimensions in 'dtrco'".to_string()).into());
    }
    let (ldt_u, n_u) = (ldt as usize, n as usize);
    require_foreign_length(SYMBOL, 0, t.len(), ldt_u.saturating_mul(n_u))?;
    require_foreign_length(SYMBOL, 4, z.len(), n_u)?;
    output[0] = dtrco(t, ldt_u, n_u, &mut z, job);
    let updates = [
        (3, real_copyback(heap, values[3], output)),
        (4, real_copyback(heap, values[4], z)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

// LINPACK `dtrco` (GNU R `src/appl/dtrco.f`): estimate of the reciprocal
// condition number of a triangular matrix. Products fused by gfortran's
// default FMA contraction (and BLAS `daxpy`) are mirrored with `mul_add`.

fn dasum(v: &[f64]) -> f64 {
    v.iter().map(|x| x.abs()).sum()
}

fn dscal(s: f64, v: &mut [f64]) {
    for x in v {
        *x *= s;
    }
}

/// `t` is column-major with leading dimension `ldt`; `job == 0` means lower
/// triangular. Returns `rcond`; `z` is the work vector (length `n`).
fn dtrco(t: &[f64], ldt: usize, n: usize, z: &mut [f64], job: i32) -> f64 {
    let lower = job == 0;
    let at = |i: usize, j: usize| t[(i - 1) + (j - 1) * ldt];
    let mut tnorm = 0.0f64;
    for j in 1..=n {
        let l = if lower { n + 1 - j } else { j };
        let i1 = if lower { j } else { 1 };
        let start = (i1 - 1) + (j - 1) * ldt;
        tnorm = tnorm.max(dasum(&t[start..start + l]));
    }
    let mut ek = 1.0f64;
    z[..n].fill(0.0);
    for kk in 1..=n {
        let k = if lower { n + 1 - kk } else { kk };
        let zk = z[k - 1];
        if zk != 0.0 {
            ek = ek.abs().copysign(-zk);
        }
        if (ek - z[k - 1]).abs() > at(k, k).abs() {
            let s = at(k, k).abs() / (ek - z[k - 1]).abs();
            dscal(s, &mut z[..n]);
            ek *= s;
        }
        let mut wk = ek - z[k - 1];
        let mut wkm = -ek - z[k - 1];
        let mut s = wk.abs();
        let mut sm = wkm.abs();
        if at(k, k) != 0.0 {
            wk /= at(k, k);
            wkm /= at(k, k);
        } else {
            wk = 1.0;
            wkm = 1.0;
        }
        if kk != n {
            let (j1, j2) = if lower { (1, k - 1) } else { (k + 1, n) };
            for j in j1..=j2 {
                sm += wkm.mul_add(at(k, j), z[j - 1]).abs();
                z[j - 1] = wk.mul_add(at(k, j), z[j - 1]);
                s += z[j - 1].abs();
            }
            if s < sm {
                let w = wkm - wk;
                wk = wkm;
                for j in j1..=j2 {
                    z[j - 1] = w.mul_add(at(k, j), z[j - 1]);
                }
            }
        }
        z[k - 1] = wk;
    }
    let s = 1.0 / dasum(&z[..n]);
    dscal(s, &mut z[..n]);
    let mut ynorm = 1.0f64;
    for kk in 1..=n {
        let k = if lower { kk } else { n + 1 - kk };
        if z[k - 1].abs() > at(k, k).abs() {
            let s = at(k, k).abs() / z[k - 1].abs();
            dscal(s, &mut z[..n]);
            ynorm *= s;
        }
        if at(k, k) != 0.0 {
            z[k - 1] /= at(k, k);
        } else {
            z[k - 1] = 1.0;
        }
        let i1 = if lower { k + 1 } else { 1 };
        if kk < n {
            let w = -z[k - 1];
            for off in 0..(n - kk) {
                let i = i1 + off;
                z[i - 1] = w.mul_add(at(i, k), z[i - 1]);
            }
        }
    }
    let s = 1.0 / dasum(&z[..n]);
    dscal(s, &mut z[..n]);
    ynorm *= s;
    if tnorm != 0.0 { ynorm / tnorm } else { 0.0 }
}
