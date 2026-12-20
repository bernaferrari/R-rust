//! LINPACK/BLAS kernels exactly as the Fortran reference arranges — the
//! column-pivoted QR decomposition dqrdc and the dqrsl solve application the
//! loess weighted least squares assembles from, with the vector BLAS they
//! share. All indexing inside is zero-based over the leading dimension; the
//! arithmetic order follows the original statement-for-statement exactly so
//! rounding matches bit-for-bit.

#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::manual_clamp,
    clippy::assign_op_pattern,
    clippy::manual_swap
)]
// Fortran statement order and explicit indexing are intentional: they preserve
// GNU/LINPACK rounding behavior bit-for-bit.
/// ddot — double precision dot product with unit strides.
pub fn ddot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y.iter()).map(|(a, b)| a * b).sum()
}

/// daxpy — y += a * x with unit strides.
pub fn daxpy(a: f64, x: &[f64], y: &mut [f64]) {
    for (yi, xi) in y.iter_mut().zip(x.iter()) {
        *yi += a * xi;
    }
}

/// Euclidean norm exactly as dnrm2's scaled accumulation.
pub fn dnrm2(x: &[f64]) -> f64 {
    let mut scale = 0.0f64;
    let mut ssq = 1.0f64;
    for &v in x {
        if v != 0.0 {
            let av = v.abs();
            if scale < av {
                let t = scale / av;
                ssq = 1.0 + ssq * t * t;
                scale = av;
            } else {
                let t = av / scale;
                ssq += t * t;
            }
        }
    }
    scale * ssq.sqrt()
}

/// dqrdc — LINPACK QR decomposition with column pivoting, exactly as the
/// reference implementation arranges the arithmetic: the subcolumn scaled by
/// its signed norm including the diagonal, the diagonal incremented by one,
/// reflections applied through the dot/daxpy pair, norms downdated with the
/// 0.05 recompute threshold, qraux carrying the pre-swap diagonal and the R
/// diagonal left as the negative norm. `x` is n×p column-major with leading
/// dimension n; `jpvt` answers the original 1-based column index now sitting
/// at each position.
pub fn dqrdc(x: &mut [f64], n: usize, p: usize, qraux: &mut [f64], jpvt: &mut [i64], pivot: bool) {
    let at = |i: usize, j: usize| i + j * n;
    let mut work = vec![0.0f64; p];
    let mut nrm = vec![0.0f64; p];
    for j in 0..p {
        jpvt[j] = (j + 1) as i64;
        qraux[j] = 0.0;
    }
    for j in 0..p {
        let col: Vec<f64> = (0..n).map(|i| x[at(i, j)]).collect();
        nrm[j] = dnrm2(&col);
        work[j] = nrm[j];
    }
    let lup = n.min(p);
    for l in 0..lup {
        if pivot && l + 1 < p {
            let mut maxj = l;
            for j in (l + 1)..p {
                if nrm[j] > nrm[maxj] {
                    maxj = j;
                }
            }
            if maxj != l {
                for i in 0..n {
                    x.swap(at(i, l), at(i, maxj));
                }
                nrm.swap(l, maxj);
                work.swap(l, maxj);
                jpvt.swap(l, maxj);
            }
        }
        qraux[l] = 0.0;
        if l + 1 == n {
            continue;
        }
        let col: Vec<f64> = (l..n).map(|i| x[at(i, l)]).collect();
        let mut nrmxl = dnrm2(&col);
        if nrmxl == 0.0 {
            continue;
        }
        if x[at(l, l)] != 0.0 {
            nrmxl = nrmxl.copysign(x[at(l, l)]);
        }
        // Scale the entire subcolumn including the diagonal, then increment.
        for i in l..n {
            x[at(i, l)] /= nrmxl;
        }
        x[at(l, l)] += 1.0;
        // Apply the reflection to the remaining columns.
        for j in (l + 1)..p {
            let mut t = 0.0;
            for i in l..n {
                t += x[at(i, l)] * x[at(i, j)];
            }
            t = -t / x[at(l, l)];
            for i in l..n {
                x[at(i, j)] += t * x[at(i, l)];
            }
            if pivot && x[at(l, j)] != 0.0 && nrm[j] != 0.0 {
                let mut tt = 1.0 - (x[at(l, j)].abs() / nrm[j]).powi(2);
                tt = tt.max(0.0);
                let t = tt;
                let ratio = nrm[j] / work[j];
                let tt2 = 1.0 + 0.05 * tt * ratio * ratio;
                if tt2 != 1.0 {
                    nrm[j] *= t.sqrt();
                } else {
                    let colj: Vec<f64> = ((l + 1)..n).map(|i| x[at(i, j)]).collect();
                    nrm[j] = dnrm2(&colj);
                    work[j] = nrm[j];
                }
            }
        }
        qraux[l] = x[at(l, l)];
        x[at(l, l)] = -nrmxl;
    }
}

/// The dqrsl pair the loess kernel consumes: qty = Qᵀ b exactly as LINPACK's
/// accumulation dividing by qraux, then R c = qty[0..k] by back substitution
/// with the pivot permutation undone in the answer order.
pub fn qr_solve(
    x: &[f64],
    qraux: &[f64],
    jpvt: &[i64],
    b: &[f64],
    n: usize,
    p: usize,
    k: usize,
) -> Vec<f64> {
    let at = |i: usize, j: usize| i + j * n;
    let mut qy = b.to_vec();
    let ju = k.min(if n > 0 { n - 1 } else { 0 });
    for j in 0..ju {
        if qraux[j] != 0.0 {
            // LINPACK restores x(j,j) = qraux(j) for the reflection exactly —
            // the packed R diagonal is not the Householder component.
            let mut t = qraux[j] * qy[j];
            for i in (j + 1)..n {
                t += x[at(i, j)] * qy[i];
            }
            t = -t / qraux[j];
            qy[j] += t * qraux[j];
            for i in (j + 1)..n {
                qy[i] += t * x[at(i, j)];
            }
        }
    }
    let mut c = vec![0.0f64; k];
    if k > 0 {
        c[k - 1] = qy[k - 1] / x[at(k - 1, k - 1)];
        for jj in (0..k - 1).rev() {
            let mut acc = qy[jj];
            for i in (jj + 1)..k {
                acc -= x[at(jj, i)] * c[i];
            }
            c[jj] = acc / x[at(jj, jj)];
        }
    }
    // Un-permute: position j of the pivoted factorization answers original
    // column jpvt[j]; coefficients beyond rank k are zero exactly as LINPACK.
    let mut coef = vec![0.0f64; p];
    for j in 0..p {
        // dqrdc job=0 never initializes jpvt; in that arrangement column j
        // is already its own original position. The pivoted convenience path
        // above still supplies the permutation explicitly.
        let raw = jpvt.get(j).copied().unwrap_or(0);
        let orig = if raw == 0 {
            j
        } else {
            raw.unsigned_abs() as usize - 1
        };
        coef[orig] = if j < k { c[j] } else { 0.0 };
    }
    coef
}

/// qty_only — the Qᵀ b application alone, answering the transformed vector.
/// The covariance machinery consumes it for the leverage computations.
pub fn qty(x: &[f64], qraux: &[f64], b: &[f64], n: usize, k: usize) -> Vec<f64> {
    let at = |i: usize, j: usize| i + j * n;
    let mut qy = b.to_vec();
    let ju = k.min(if n > 0 { n - 1 } else { 0 });
    for j in 0..ju {
        if qraux[j] != 0.0 {
            let mut t = qraux[j] * qy[j];
            for i in (j + 1)..n {
                t += x[at(i, j)] * qy[i];
            }
            t = -t / qraux[j];
            qy[j] += t * qraux[j];
            for i in (j + 1)..n {
                qy[i] += t * x[at(i, j)];
            }
        }
    }
    qy
}

// ----------------------------------------------------------------------------
// Exact indexed BLAS/LINPACK machinery used by GNU loess. These variants keep
// one-based Fortran positions at their call sites and use explicit fused
// multiply-adds where the AArch64 reference build contracts the scalar loop.
// They are separate from the older convenience wrappers above so the loess
// SVD path can control every rounding boundary explicitly.

#[inline]
fn ix1(i: usize, j: usize, ld: usize) -> usize {
    (i - 1) + (j - 1) * ld
}

pub fn ddot_indexed(
    n: usize,
    x: &[f64],
    sx: usize,
    incx: usize,
    y: &[f64],
    sy: usize,
    incy: usize,
) -> f64 {
    // The Wasm reflector already uses a sequential, non-fused dot.
    // Use the same order when constructing LOESS's local QR factors.
    if cfg!(target_arch = "wasm32") && n > 0 && incx == 1 && incy == 1 {
        return ddot(&x[sx..sx + n], &y[sy..sy + n]);
    }
    if incx == 1 && incy == 1 && n >= 32 {
        // VORTEX/NEOVERSEN1 OpenBLAS dot.c: thirty-two contiguous entries
        // per block in eight two-lane vector accumulators, with fused
        // multiply-adds in each lane. The reduction tree and scalar tail are
        // exactly those of dot_kernel_asimd.c.
        let mut lanes = [[0.0f64; 2]; 8];
        let blocks = n / 32;
        for block in 0..blocks {
            let block_base = block * 32;
            for half in 0..2 {
                let base = sx + block_base + half * 16;
                let ybase = sy + block_base + half * 16;
                for reg in 0..8 {
                    let off = reg * 2;
                    lanes[reg][0] = x[base + off].mul_add(y[ybase + off], lanes[reg][0]);
                    lanes[reg][1] = x[base + off + 1].mul_add(y[ybase + off + 1], lanes[reg][1]);
                }
            }
        }
        for lane in 0..2 {
            lanes[0][lane] += lanes[1][lane];
            lanes[2][lane] += lanes[3][lane];
            lanes[4][lane] += lanes[5][lane];
            lanes[6][lane] += lanes[7][lane];
            lanes[0][lane] += lanes[2][lane];
            lanes[4][lane] += lanes[6][lane];
            lanes[0][lane] += lanes[4][lane];
        }
        let mut acc = lanes[0][0] + lanes[0][1];
        for i in blocks * 32..n {
            acc = x[sx + i].mul_add(y[sy + i], acc);
        }
        return acc;
    }
    // Below the vector-kernel threshold (and for strided input) OpenBLAS is
    // the scalar fmadd chain. This is the shape used by the nf-neighborhood
    // LINPACK calls in small and medium loess fits.
    let mut acc = 0.0;
    let mut ix = sx;
    let mut iy = sy;
    for _ in 0..n {
        acc = x[ix].mul_add(y[iy], acc);
        ix += incx;
        iy += incy;
    }
    acc
}

pub fn daxpy_indexed(
    n: usize,
    a: f64,
    x: &[f64],
    sx: usize,
    incx: usize,
    y: &mut [f64],
    sy: usize,
    incy: usize,
) {
    if cfg!(target_arch = "wasm32") && n > 0 && incx == 1 && incy == 1 {
        return daxpy(a, &x[sx..sx + n], &mut y[sy..sy + n]);
    }
    let mut ix = sx;
    let mut iy = sy;
    for _ in 0..n {
        y[iy] = a.mul_add(x[ix], y[iy]);
        ix += incx;
        iy += incy;
    }
}

pub fn dscal_indexed(n: usize, a: f64, x: &mut [f64], sx: usize, incx: usize) {
    let mut ix = sx;
    for _ in 0..n {
        x[ix] *= a;
        ix += incx;
    }
}

pub fn dnrm2_indexed(n: usize, x: &[f64], sx: usize, incx: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let mut scale = 0.0f64;
    let mut ssq = 1.0f64;
    let mut ix = sx;
    for _ in 0..n {
        let v = x[ix];
        if v != 0.0 {
            let av = v.abs();
            if scale < av {
                let t = scale / av;
                let t2 = t * t;
                ssq = 1.0 + ssq * t2;
                scale = av;
            } else {
                let t = av / scale;
                ssq = crate::kernel_madd(t, t, ssq);
            }
        }
        ix += incx;
    }
    scale * ssq.sqrt()
}

/// Reference BLAS drotg: answer (r, z, c, s), the first two being the
/// overwritten a/b slots in the Fortran interface.
pub fn drotg_indexed(a: f64, b: f64) -> (f64, f64, f64, f64) {
    // OpenBLAS interface/rotg.c on AArch64. The generated instruction order
    // is visible in libopenblas: scale first, sigma×scale before the root,
    // bb² rounded, then aa² fused into it, and a second rounded multiply by
    // the root.
    let ada = a.abs();
    let adb = b.abs();
    if adb == 0.0 {
        return (a, 0.0, 1.0, 0.0);
    }
    if ada == 0.0 {
        return (b, 1.0, 0.0, 1.0);
    }
    let maxab = ada.max(adb);
    let scale = maxab.max(f64::MIN_POSITIVE).min(1.0 / f64::MIN_POSITIVE);
    let sigma = if ada > adb {
        1.0f64.copysign(a)
    } else {
        1.0f64.copysign(b)
    };
    let aa = a / scale;
    let bb = b / scale;
    let bb2 = bb * bb;
    let root = aa.mul_add(aa, bb2).sqrt();
    let r = (sigma * scale) * root;
    let c = a / r;
    let s = b / r;
    let mut z = 1.0;
    if ada > adb {
        z = s;
    }
    if ada <= adb && c != 0.0 {
        z = 1.0 / c;
    }
    (r, z, c, s)
}

pub fn drot_indexed(
    n: usize,
    x: &mut [f64],
    sx: usize,
    incx: usize,
    y: &mut [f64],
    sy: usize,
    incy: usize,
    c: f64,
    s: f64,
) {
    let mut ix = sx;
    let mut iy = sy;
    for _ in 0..n {
        let xv = x[ix];
        let yv = y[iy];
        // GNU/OpenBLAS evaluates the two rotation rows as independent fused
        // multiply-adds on AArch64: first row c*x fused against s*y, second
        // c*y fused against -(s*x).
        x[ix] = s.mul_add(yv, c * xv);
        y[iy] = (-s).mul_add(xv, c * yv);
        ix += incx;
        iy += incy;
    }
}

/// dqrdc with job=0 — no pivoting — exactly as LINPACK arranges. `x` is
/// n×p column-major with leading dimension `ldx`; qraux and jpvt use one-based
/// positions by convention, with element zero left unused by callers.
pub fn dqrdc_job0(x: &mut [f64], ldx: usize, n: usize, p: usize, qraux: &mut [f64]) {
    let lup = n.min(p);
    for l in 1..=lup {
        qraux[l] = 0.0;
        if l == n {
            continue;
        }
        let len = n - l + 1;
        let diag = ix1(l, l, ldx);
        let mut nrmxl = dnrm2_indexed(len, x, diag, 1);
        if nrmxl == 0.0 {
            continue;
        }
        if x[diag] != 0.0 {
            nrmxl = nrmxl.copysign(x[diag]);
        }
        dscal_indexed(len, 1.0 / nrmxl, x, diag, 1);
        x[diag] += 1.0;
        for j in (l + 1)..=p {
            let colj = ix1(l, j, ldx);
            let t = -ddot_indexed(len, x, diag, 1, x, colj, 1) / x[diag];
            let xc = x[diag..diag + len].to_vec();
            daxpy_indexed(len, t, &xc, 0, 1, x, colj, 1);
        }
        qraux[l] = x[diag];
        x[diag] = -nrmxl;
    }
}

// The stored diagonal belongs to R. Use the leading entry of the
// Householder vector from qraux instead. On Wasm, walk the contiguous
// tail directly with separate rounding, avoiding the temporary vector
// and software FMA in every LOESS leverage calculation.
fn apply_reflector(column: &[f64], head: f64, y: &mut [f64]) {
    if cfg!(target_arch = "wasm32") {
        let dot = column[1..]
            .iter()
            .zip(&y[1..])
            .fold(head * y[0], |sum, (&x, &v)| sum + x * v);
        let t = -dot / head;
        y[0] += t * head;
        daxpy(t, &column[1..], &mut y[1..]);
    } else {
        // Retain the native OpenBLAS reduction order, including its vector lanes.
        let mut house = column.to_vec();
        house[0] = head;
        let t = -ddot_indexed(house.len(), &house, 0, 1, y, 0, 1) / head;
        daxpy_indexed(house.len(), t, &house, 0, 1, y, 0, 1);
    }
}

/// LINPACK dqrsl for job=1000: overwrite `qty` with Qᵀy.
pub fn dqrsl_qty(x: &[f64], ldx: usize, n: usize, k: usize, qraux: &[f64], qty: &mut [f64]) {
    let ju = k.min(n.saturating_sub(1));
    for j in 1..=ju {
        if qraux[j] == 0.0 {
            continue;
        }
        let start = ix1(j, j, ldx);
        apply_reflector(&x[start..start + (n - j + 1)], qraux[j], &mut qty[j - 1..n]);
    }
}

/// LINPACK dqrsl for job=10000: overwrite `qy` with Qy.
pub fn dqrsl_qy(x: &[f64], ldx: usize, n: usize, k: usize, qraux: &[f64], qy: &mut [f64]) {
    let ju = k.min(n.saturating_sub(1));
    for jj in 1..=ju {
        let j = ju - jj + 1;
        if qraux[j] == 0.0 {
            continue;
        }
        let start = ix1(j, j, ldx);
        apply_reflector(&x[start..start + (n - j + 1)], qraux[j], &mut qy[j - 1..n]);
    }
}

/// LINPACK dsvdc specialized to the storage arrangement GNU loess uses:
/// x and the left-vector matrix u are the same column-major array, and the
/// right-vector matrix v is separate. Scalar arrays use one-based positions
/// and must have length at least p+1 (work at least n+1). Matrix indexing is
/// one-based at the statement level through `ix1`.
pub fn dsvdc_xu(
    xu: &mut [f64],
    ldx: usize,
    n: usize,
    p: usize,
    s: &mut [f64],
    e: &mut [f64],
    v: &mut [f64],
    ldv: usize,
    work: &mut [f64],
    job: i32,
) -> i32 {
    let jobu = (job.rem_euclid(100)) / 10;
    let mut ncu = n;
    if jobu > 1 {
        ncu = n.min(p);
    }
    let wantu = jobu != 0;
    let wantv = job.rem_euclid(10) != 0;
    let mut info = 0i32;
    let nct = (n.saturating_sub(1)).min(p);
    let nrt = (p.saturating_sub(2)).min(n);
    let lu = nct.max(nrt);
    for l in 1..=lu {
        let lp1 = l + 1;
        if l <= nct {
            let len = n - l + 1;
            let diag = ix1(l, l, ldx);
            s[l] = dnrm2_indexed(len, xu, diag, 1);
            if s[l] != 0.0 {
                if xu[diag] != 0.0 {
                    s[l] = s[l].copysign(xu[diag]);
                }
                dscal_indexed(len, 1.0 / s[l], xu, diag, 1);
                xu[diag] += 1.0;
            }
            s[l] = -s[l];
        }
        if p >= lp1 {
            for j in lp1..=p {
                if l <= nct && s[l] != 0.0 {
                    let len = n - l + 1;
                    let diag = ix1(l, l, ldx);
                    let colj = ix1(l, j, ldx);
                    let t = -ddot_indexed(len, xu, diag, 1, xu, colj, 1) / xu[diag];
                    let xc = xu[diag..diag + len].to_vec();
                    daxpy_indexed(len, t, &xc, 0, 1, xu, colj, 1);
                }
                e[j] = xu[ix1(l, j, ldx)];
            }
        }
        // In GNU's call x and u are identical storage, so the transformation
        // copy into u is already present by construction.
        if l <= nrt {
            let lenp = p - l;
            let ep1 = lp1;
            e[l] = dnrm2_indexed(lenp, e, ep1, 1);
            if e[l] != 0.0 {
                if e[ep1] != 0.0 {
                    e[l] = e[l].copysign(e[ep1]);
                }
                dscal_indexed(lenp, 1.0 / e[l], e, ep1, 1);
                e[ep1] += 1.0;
            }
            e[l] = -e[l];
            if lp1 <= n && e[l] != 0.0 {
                for i in lp1..=n {
                    work[i] = 0.0;
                }
                for j in lp1..=p {
                    let xstart = ix1(lp1, j, ldx);
                    let rowlen = n - l;
                    let wstart = lp1;
                    daxpy_indexed(rowlen, e[j], xu, xstart, 1, work, wstart, 1);
                }
                for j in lp1..=p {
                    let xstart = ix1(lp1, j, ldx);
                    let rowlen = n - l;
                    let coef = -e[j] / e[ep1];
                    let wc = work[lp1..lp1 + rowlen].to_vec();
                    daxpy_indexed(rowlen, coef, &wc, 0, 1, xu, xstart, 1);
                }
            }
            if wantv {
                for i in lp1..=p {
                    v[ix1(i, l, ldv)] = e[i];
                }
            }
        }
    }

    let m = p.min(n + 1);
    let nctp1 = nct + 1;
    let nrtp1 = nrt + 1;
    if nct < p {
        s[nctp1] = xu[ix1(nctp1, nctp1, ldx)];
    }
    if n < m {
        s[m] = 0.0;
    }
    if nrtp1 < m {
        e[nrtp1] = xu[ix1(nrtp1, m, ldx)];
    }
    e[m] = 0.0;

    if wantu {
        if ncu >= nctp1 {
            for j in nctp1..=ncu {
                for i in 1..=n {
                    xu[ix1(i, j, ldx)] = 0.0;
                }
                xu[ix1(j, j, ldx)] = 1.0;
            }
        }
        for ll in 1..=nct {
            let l = nct - ll + 1;
            if s[l] != 0.0 {
                let lp1 = l + 1;
                if ncu >= lp1 {
                    for j in lp1..=ncu {
                        let len = n - l + 1;
                        let diag = ix1(l, l, ldx);
                        let colj = ix1(l, j, ldx);
                        let t = -ddot_indexed(len, xu, diag, 1, xu, colj, 1) / xu[diag];
                        let uc = xu[diag..diag + len].to_vec();
                        daxpy_indexed(len, t, &uc, 0, 1, xu, colj, 1);
                    }
                }
                let len = n - l + 1;
                let diag = ix1(l, l, ldx);
                dscal_indexed(len, -1.0, xu, diag, 1);
                xu[diag] += 1.0;
                for i in 1..l {
                    xu[ix1(i, l, ldx)] = 0.0;
                }
            } else {
                for i in 1..=n {
                    xu[ix1(i, l, ldx)] = 0.0;
                }
                xu[ix1(l, l, ldx)] = 1.0;
            }
        }
    }

    if wantv {
        for ll in 1..=p {
            let l = p - ll + 1;
            let lp1 = l + 1;
            if l <= nrt && e[l] != 0.0 {
                for j in lp1..=p {
                    let len = p - l;
                    let start_l = ix1(lp1, l, ldv);
                    let start_j = ix1(lp1, j, ldv);
                    let t = -ddot_indexed(len, v, start_l, 1, v, start_j, 1) / v[start_l];
                    let vc = v[start_l..start_l + len].to_vec();
                    daxpy_indexed(len, t, &vc, 0, 1, v, start_j, 1);
                }
            }
            for i in 1..=p {
                v[ix1(i, l, ldv)] = 0.0;
            }
            v[ix1(l, l, ldv)] = 1.0;
        }
    }

    let maxit = 30;
    let mm = m;
    let mut mc = m;
    let mut iter = 0i32;
    let mut l = 0usize;
    loop {
        if mc == 0 {
            break;
        }
        if iter >= maxit {
            info = mc as i32;
            break;
        }

        // Inspect for negligible elements exactly as the modified relative
        // convergence tests arrange.
        let kase;
        loop {
            let mut found = false;
            for ll in 1..=mm {
                l = mc - ll;
                if l == 0 {
                    found = true;
                    break;
                }
                let test = s[l].abs() + s[l + 1].abs();
                let ztest = test + e[l].abs();
                let acc = (test - ztest).abs() / (1.0e-100 + test);
                if acc <= 1.0e-15 {
                    e[l] = 0.0;
                    found = true;
                    break;
                }
            }
            if found || mm == 0 {
                break;
            }
        }
        if l != mc.saturating_sub(1) {
            let lp1 = l + 1;
            let mp1 = mc + 1;
            let mut ls = 0usize;
            for lls in lp1..=mp1 {
                ls = mc + lp1 - lls;
                if ls == l {
                    break;
                }
                let mut test = 0.0;
                if ls != mm {
                    test += e[ls].abs();
                }
                if ls != l + 1 {
                    test += e[ls - 1].abs();
                }
                let ztest = test + s[ls].abs();
                let acc = (test - ztest).abs() / (1.0e-100 + test);
                if acc <= 1.0e-15 {
                    s[ls] = 0.0;
                    break;
                }
            }
            if ls == l {
                kase = 3;
            } else if ls == mc {
                kase = 1;
            } else {
                kase = 2;
                l = ls;
            }
        } else {
            kase = 4;
        }
        l += 1;

        match kase {
            1 => {
                let mm1 = mc - 1;
                let mut f = e[mc - 1];
                e[mc - 1] = 0.0;
                for kk in l..=mm1 {
                    let k = mm1 - kk + l;
                    let t1 = s[k];
                    let (r, _z, cs, sn) = drotg_indexed(t1, f);
                    s[k] = r;
                    if k != l {
                        f = -sn * e[k - 1];
                        e[k - 1] = cs * e[k - 1];
                    }
                    if wantv {
                        drot_columns(p, v, ldv, k, mm, cs, sn);
                    }
                }
            }
            2 => {
                let mut f = e[l - 1];
                e[l - 1] = 0.0;
                for k in l..=mc {
                    let t1 = s[k];
                    let (r, _z, cs, sn) = drotg_indexed(t1, f);
                    s[k] = r;
                    f = -sn * e[k];
                    e[k] = cs * e[k];
                    if wantu {
                        drot_columns(n, xu, ldx, k, l - 1, cs, sn);
                    }
                }
            }
            3 => {
                let scale = s[mc]
                    .abs()
                    .max(s[mc - 1].abs())
                    .max(e[mc - 1].abs())
                    .max(s[l].abs())
                    .max(e[l].abs());
                let sm = s[mc] / scale;
                let smm1 = s[mc - 1] / scale;
                let emm1 = e[mc - 1] / scale;
                let sl = s[l] / scale;
                let el = e[l] / scale;
                let prod = (smm1 + sm) * (smm1 - sm);
                let b = emm1.mul_add(emm1, prod) / 2.0;
                let tcm = sm * emm1;
                let c = tcm * tcm;
                let mut shift = 0.0;
                if b != 0.0 || c != 0.0 {
                    shift = b.mul_add(b, c).sqrt();
                    if b < 0.0 {
                        shift = -shift;
                    }
                    shift = c / (b + shift);
                }
                let mut f = (sl + sm).mul_add(sl - sm, shift);
                let mut g = sl * el;
                let mm1 = mc - 1;
                for k in l..=mm1 {
                    let (r, _z, cs, sn) = drotg_indexed(f, g);
                    f = r;
                    if k != l {
                        e[k - 1] = f;
                    }
                    f = cs.mul_add(s[k], sn * e[k]);
                    e[k] = cs.mul_add(e[k], -(sn * s[k]));
                    g = sn * s[k + 1];
                    s[k + 1] = cs * s[k + 1];
                    if wantv {
                        drot_columns(p, v, ldv, k, k + 1, cs, sn);
                    }
                    let (r2, _z2, cs2, sn2) = drotg_indexed(f, g);
                    let f2 = r2;
                    s[k] = f2;
                    f = cs2.mul_add(e[k], sn2 * s[k + 1]);
                    // gfortran rounds the -sn*e product and fuses cs*s(k+1)
                    // into the addition in this second Givens update.
                    s[k + 1] = cs2.mul_add(s[k + 1], (-sn2) * e[k]);
                    g = sn2 * e[k + 1];
                    e[k + 1] = cs2 * e[k + 1];
                    if wantu && k < n {
                        drot_columns(n, xu, ldx, k, k + 1, cs2, sn2);
                    }
                    let _ = r2;
                }
                e[mc - 1] = f;
                iter += 1;
            }
            _ => {
                if s[l] < 0.0 {
                    s[l] = -s[l];
                    if wantv {
                        dscal_indexed(p, -1.0, v, ix1(1, l, ldv), 1);
                    }
                }
                while l != mm && s[l] < s[l + 1] {
                    let t = s[l];
                    s[l] = s[l + 1];
                    s[l + 1] = t;
                    if wantv && l < p {
                        dswap_columns(p, v, ldv, l, l + 1);
                    }
                    if wantu && l < n {
                        dswap_columns(n, xu, ldx, l, l + 1);
                    }
                    l += 1;
                }
                iter = 0;
                mc -= 1;
            }
        }
    }
    info
}

fn drot_columns(nrows: usize, mat: &mut [f64], ld: usize, c1: usize, c2: usize, cs: f64, sn: f64) {
    let s1 = ix1(1, c1, ld);
    let s2 = ix1(1, c2, ld);
    // Both output rows read the pre-rotation pair exactly as drot arranges.
    let xold = mat[s1..s1 + nrows].to_vec();
    let yold = mat[s2..s2 + nrows].to_vec();
    for i in 0..nrows {
        mat[s1 + i] = sn.mul_add(yold[i], cs * xold[i]);
        mat[s2 + i] = (-sn).mul_add(xold[i], cs * yold[i]);
    }
}

fn dswap_columns(nrows: usize, mat: &mut [f64], ld: usize, c1: usize, c2: usize) {
    for i in 1..=nrows {
        let a = ix1(i, c1, ld);
        let b = ix1(i, c2, ld);
        mat.swap(a, b);
    }
}
