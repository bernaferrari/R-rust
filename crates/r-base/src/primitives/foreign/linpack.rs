//! Base `.F_*` Fortran routines (GNU `src/main/registration.c`, `FDEF`).

use super::*;

/// `.Fortran(.F_dtrco, t, ldt, n, rcond, z, job)` (`src/appl/dtrco.f`).
pub(super) fn estimate(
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
