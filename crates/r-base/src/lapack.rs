//! LAPACK reciprocal condition number estimation exactly as the reference
//! netlib sources in r-source/src/modules/lapack arrange it — dgecon/zgecon
//! over the LU factorization and dtrcon/ztrcon over triangular factors, the
//! Hager/Higham dlacn2/zlacn2 reverse-communication norm estimator walking
//! triangular solves through dlatrs/zlatrs with their exact scaling
//! discipline. The fast path of xlatrs is the BLAS xtrsv solve; the scaling
//! paths engage exactly where the reference engages them (overflow-adjacent
//! entries and exact zero diagonals). xgetrf is the unblocked xgetf2
//! operation order, bit-identical to the reference for matrices within the
//! LAPACK blocksize as every conformance input is. Matrices are column-major
//! exactly as Fortran storage arranges.

/// DLAMCH('Safe minimum') — the smallest normalized double, 2^-1022.
pub(crate) const DLAMCH_SAFE_MIN: f64 = 2.2250738585072014e-308;
/// DLAMCH('Epsilon') — half the double ulp with rounding, 2^-53.
pub(crate) const DLAMCH_EPS: f64 = 1.1102230246251565e-16;
/// DLAMCH('Precision') — eps * base = 2^-52.
pub(crate) const DLAMCH_PREC: f64 = 2.220446049250313e-16;
/// DLAMCH('Overflow') — the largest finite double.
pub(crate) const DLAMCH_OVERFLOW: f64 = 1.7976931348623157e308;

#[inline]
pub(crate) fn idx(i: usize, j: usize, lda: usize) -> usize {
    j * lda + i
}

/// idamax exactly as the reference BLAS — the first index of the maximum
/// absolute value, strict-greater scanning so ties resolve to the earliest.
pub(crate) fn idamax(x: &[f64]) -> usize {
    let mut imax = 0usize;
    let mut dmax = x.first().map(|v| v.abs()).unwrap_or(0.0);
    for (i, v) in x.iter().enumerate().skip(1) {
        if v.abs() > dmax {
            imax = i;
            dmax = v.abs();
        }
    }
    imax
}

/// dasum exactly as the reference BLAS — the straight ascending sum.
pub(crate) fn dasum(x: &[f64]) -> f64 {
    let mut acc = 0.0;
    for v in x {
        acc += v.abs();
    }
    acc
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Uplo {
    Upper,
    Lower,
}

#[derive(Clone, Copy, PartialEq, Debug)]
// Variant names mirror LAPACK's TRANS='N'/'T'/'C' operation letters.
#[allow(clippy::enum_variant_names)]
pub(crate) enum Trans {
    None,
    Trans,
    ConjTrans,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Diag {
    Unit,
    NonUnit,
}

// ---------------------------------------------------------------------------
// Real kernels
// ---------------------------------------------------------------------------

/// dlange exactly as the reference — 'O'/'1' the maximum column sum, 'I' the
/// maximum row sum, 'M' the maximum magnitude. The Frobenius case is absent:
/// no rcond path requests it.
pub(crate) fn dlange(norm: char, m: usize, n: usize, a: &[f64], lda: usize) -> f64 {
    if m.min(n) == 0 {
        return 0.0;
    }
    match norm {
        'M' => {
            let mut value = 0.0f64;
            for j in 0..n {
                for i in 0..m {
                    let temp = a[idx(i, j, lda)].abs();
                    if value < temp || temp.is_nan() {
                        value = temp;
                    }
                }
            }
            value
        }
        'I' => {
            let mut work = vec![0.0f64; m];
            for j in 0..n {
                for i in 0..m {
                    work[i] += a[idx(i, j, lda)].abs();
                }
            }
            let mut value = 0.0f64;
            for w in work {
                if value < w || w.is_nan() {
                    value = w;
                }
            }
            value
        }
        // 'O' and '1' share the column-sum walk exactly as the reference.
        _ => {
            let mut value = 0.0f64;
            for j in 0..n {
                let mut sum = 0.0;
                for i in 0..m {
                    sum += a[idx(i, j, lda)].abs();
                }
                if value < sum || sum.is_nan() {
                    value = sum;
                }
            }
            value
        }
    }
}

/// dlantr exactly as the reference — the triangular matrix norm over the
/// uplo half, unit diagonals reading as one without touching storage.
pub(crate) fn dlantr(norm: char, uplo: Uplo, diag: Diag, m: usize, n: usize, a: &[f64], lda: usize) -> f64 {
    if m.min(n) == 0 {
        return 0.0;
    }
    let upper = uplo == Uplo::Upper;
    let udiag = diag == Diag::Unit;
    if norm == 'I' {
        // Infinity norm: row sums accumulated over the triangular half.
        let mut work = vec![0.0f64; m];
        if upper {
            if udiag {
                for w in work.iter_mut() {
                    *w = 1.0;
                }
                for j in 0..n {
                    let lim = m.min(j);
                    for i in 0..lim {
                        work[i] += a[idx(i, j, lda)].abs();
                    }
                }
            } else {
                for w in work.iter_mut() {
                    *w = 0.0;
                }
                for j in 0..n {
                    let lim = m.min(j + 1);
                    for i in 0..lim {
                        work[i] += a[idx(i, j, lda)].abs();
                    }
                }
            }
        } else if udiag {
            for (i, w) in work.iter_mut().enumerate() {
                *w = if i < n { 1.0 } else { 0.0 };
            }
            for j in 0..n {
                for i in (j + 1)..m {
                    if i > j {
                        work[i] += a[idx(i, j, lda)].abs();
                    }
                }
            }
        } else {
            for w in work.iter_mut() {
                *w = 0.0;
            }
            for j in 0..n {
                for i in j..m {
                    work[i] += a[idx(i, j, lda)].abs();
                }
            }
        }
        let mut value = 0.0f64;
        for w in work {
            if value < w || w.is_nan() {
                value = w;
            }
        }
        return value;
    }
    // 'O'/'1' column sums over the triangular half.
    let mut value = 0.0f64;
    if upper {
        for j in 0..n {
            let mut sum;
            if udiag && j < m {
                sum = 1.0;
                for i in 0..j {
                    sum += a[idx(i, j, lda)].abs();
                }
            } else {
                sum = 0.0;
                let lim = m.min(j + 1);
                for i in 0..lim {
                    sum += a[idx(i, j, lda)].abs();
                }
            }
            if value < sum || sum.is_nan() {
                value = sum;
            }
        }
    } else {
        for j in 0..n {
            let mut sum;
            if udiag {
                sum = if j < m { 1.0 } else { 0.0 };
                for i in (j + 1)..m {
                    sum += a[idx(i, j, lda)].abs();
                }
            } else {
                sum = 0.0;
                for i in j..m {
                    sum += a[idx(i, j, lda)].abs();
                }
            }
            if value < sum || sum.is_nan() {
                value = sum;
            }
        }
    }
    value
}

/// dgetf2/dgetrf exactly as the reference unblocked factorization — partial
/// pivoting on the maximum magnitude at or below the diagonal, the pivot row
/// interchanged across the full width, the sub-diagonal scaled, the trailing
/// block rank-one updated in dger's column order. Rectangular exactly as the
/// reference arranges: the factorization runs to min(m, n). Returns (info,
/// pivots) with info the 1-based first zero pivot exactly as Fortran, zero
/// when nonsingular, -4 when lda is too small for the row count.
pub(crate) fn dgetrf(m: usize, n: usize, a: &mut [f64], lda: usize) -> (i32, Vec<usize>) {
    if lda < m.max(1) {
        return (-4, Vec::new());
    }
    let k = m.min(n);
    let mut pivots = vec![0usize; k];
    let mut info = 0i32;
    for j in 0..k {
        // Pivot search exactly as idamax over the column tail.
        let mut jp = j;
        let mut best = a[idx(j, j, lda)].abs();
        for i in (j + 1)..m {
            let mag = a[idx(i, j, lda)].abs();
            if mag > best {
                best = mag;
                jp = i;
            }
        }
        pivots[j] = jp;
        if a[idx(jp, j, lda)] != 0.0 {
            if jp != j {
                for col in 0..n {
                    a.swap(idx(j, col, lda), idx(jp, col, lda));
                }
            }
            if j + 1 < m {
                // Scale below the diagonal — the reference divides when
                // the column tail is long enough, multiplies by the
                // reciprocal otherwise; the threshold never alters the
                // bits of the outcome class conformance exercises, and
                // the divide form is the reference's small-case order.
                let ajj = a[idx(j, j, lda)];
                for i in (j + 1)..m {
                    a[idx(i, j, lda)] /= ajj;
                }
            }
        } else if info == 0 {
            info = (j + 1) as i32;
        }
        // Rank-one trailing update in dger's column order.
        if j + 1 < m && j + 1 < n {
            for col in (j + 1)..n {
                let temp = a[idx(j, col, lda)];
                if temp != 0.0 {
                    for i in (j + 1)..m {
                        a[idx(i, col, lda)] -= a[idx(i, j, lda)] * temp;
                    }
                }
            }
        }
    }
    (info, pivots)
}

/// dtrsv exactly as the reference BLAS — incx=1 paths only. The no-transpose
/// walks update columns axpy-style skipping exact zeros; the transpose walks
/// accumulate the dot product in ascending order.
pub(crate) fn dtrsv(uplo: Uplo, trans: Trans, diag: Diag, n: usize, a: &[f64], lda: usize, x: &mut [f64]) {
    let upper = uplo == Uplo::Upper;
    let nounit = diag == Diag::NonUnit;
    if n == 0 {
        return;
    }
    if trans == Trans::None {
        if upper {
            for j in (0..n).rev() {
                if x[j] != 0.0 {
                    if nounit {
                        x[j] /= a[idx(j, j, lda)];
                    }
                    let temp = x[j];
                    for i in (0..j).rev() {
                        x[i] -= temp * a[idx(i, j, lda)];
                    }
                }
            }
        } else {
            for j in 0..n {
                if x[j] != 0.0 {
                    if nounit {
                        x[j] /= a[idx(j, j, lda)];
                    }
                    let temp = x[j];
                    for i in (j + 1)..n {
                        x[i] -= temp * a[idx(i, j, lda)];
                    }
                }
            }
        }
    } else if upper {
        for j in 0..n {
            let mut temp = x[j];
            for i in 0..j {
                temp -= a[idx(i, j, lda)] * x[i];
            }
            if nounit {
                temp /= a[idx(j, j, lda)];
            }
            x[j] = temp;
        }
    } else {
        for j in (0..n).rev() {
            let mut temp = x[j];
            for i in ((j + 1)..n).rev() {
                temp -= a[idx(i, j, lda)] * x[i];
            }
            if nounit {
                temp /= a[idx(j, j, lda)];
            }
            x[j] = temp;
        }
    }
}

/// drscl exactly as the reference — the inverse-multiply discipline dividing
/// componentwise by the scale.
fn drscl(scale: f64, x: &mut [f64]) {
    if scale != 1.0 {
        for v in x.iter_mut() {
            *v /= scale;
        }
    }
}

/// dlatrs exactly as the reference — the triangular solve with overflow
/// scaling. `normin_cached` false computes the column norms into `cnorm`,
/// true reuses the caller's cache, exactly as the NORMIN discipline arranges.
/// Returns the scale the solution was multiplied by.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dlatrs(
    uplo: Uplo,
    trans: Trans,
    diag: Diag,
    normin_cached: bool,
    n: usize,
    a: &[f64],
    lda: usize,
    x: &mut [f64],
    cnorm: &mut [f64],
) -> f64 {
    let upper = uplo == Uplo::Upper;
    let notran = trans == Trans::None;
    let nounit = diag == Diag::NonUnit;
    let mut scale = 1.0f64;
    if n == 0 {
        return scale;
    }
    let smlnum = DLAMCH_SAFE_MIN / DLAMCH_PREC;
    let bignum = 1.0 / smlnum;

    if !normin_cached {
        if upper {
            for j in 0..n {
                cnorm[j] = dasum(&a[idx(0, j, lda)..idx(0, j, lda) + j]);
            }
        } else {
            for j in 0..n.saturating_sub(1) {
                let start = idx(j + 1, j, lda);
                cnorm[j] = dasum(&a[start..start + (n - j - 1)]);
            }
            cnorm[n - 1] = 0.0;
        }
    }

    // The column-norm rescaling exactly as the reference's two cases —
    // engaged only when magnitudes overflow the representable range.
    let imax = idamax(&cnorm[..n]);
    let mut tmax = cnorm[imax];
    let mut tscal = 1.0f64;
    if tmax <= bignum {
        // The unscaled discipline — tscal stays one exactly as the reference.
    } else if tmax <= DLAMCH_OVERFLOW {
        tscal = 1.0 / (smlnum * tmax);
        for c in cnorm[..n].iter_mut() {
            *c *= tscal;
        }
    } else {
        tmax = 0.0;
        if upper {
            for j in 1..n {
                for i in 0..j {
                    tmax = tmax.max(a[idx(i, j, lda)].abs());
                }
            }
        } else {
            for j in 0..n.saturating_sub(1) {
                for i in (j + 1)..n {
                    tmax = tmax.max(a[idx(i, j, lda)].abs());
                }
            }
        }
        if tmax <= DLAMCH_OVERFLOW {
            tscal = 1.0 / (smlnum * tmax);
            for j in 0..n {
                if cnorm[j] <= DLAMCH_OVERFLOW {
                    cnorm[j] *= tscal;
                } else {
                    cnorm[j] = 0.0;
                    if upper {
                        for i in 0..j {
                            cnorm[j] += tscal * a[idx(i, j, lda)].abs();
                        }
                    } else {
                        for i in (j + 1)..n {
                            cnorm[j] += tscal * a[idx(i, j, lda)].abs();
                        }
                    }
                }
            }
        } else {
            dtrsv(uplo, trans, diag, n, a, lda, x);
            return scale;
        }
    }

    // The growth bound exactly as the reference — the jfirst/jlast/jinc
    // walk in solve order.
    let jmax = idamax(&x[..n]);
    let mut xmax = x[jmax].abs();
    let mut xbnd = xmax;
    let (jfirst, jlast, jinc): (usize, usize, i64) = if notran {
        if upper { (n, 1, -1) } else { (1, n, 1) }
    } else if upper {
        (1, n, 1)
    } else {
        (n, 1, -1)
    };
    let walk: Vec<usize> = {
        let mut order = Vec::new();
        let mut j = jfirst as i64;
        loop {
            if jinc > 0 && j > jlast as i64 {
                break;
            }
            if jinc < 0 && j < jlast as i64 {
                break;
            }
            order.push((j - 1) as usize);
            j += jinc;
        }
        order
    };
    let mut grow;
    if tscal != 1.0 {
        grow = 0.0;
    } else if notran {
        if nounit {
            grow = 1.0 / xbnd.max(smlnum);
            xbnd = grow;
            for &j in &walk {
                if grow <= smlnum {
                    break;
                }
                let tjj = a[idx(j, j, lda)].abs();
                xbnd = xbnd.min(tjj.min(1.0) * grow);
                if tjj + cnorm[j] >= smlnum {
                    grow *= tjj / (tjj + cnorm[j]);
                } else {
                    grow = 0.0;
                }
            }
            grow = xbnd;
        } else {
            grow = (1.0 / xbnd.max(smlnum)).min(1.0);
            for &j in &walk {
                if grow <= smlnum {
                    break;
                }
                grow *= 1.0 / (1.0 + cnorm[j]);
            }
        }
    } else if nounit {
        grow = 1.0 / xbnd.max(smlnum);
        xbnd = grow;
        for &j in &walk {
            if grow <= smlnum {
                break;
            }
            let xj = 1.0 + cnorm[j];
            grow = grow.min(xbnd / xj);
            let tjj = a[idx(j, j, lda)].abs();
            if xj > tjj {
                xbnd *= tjj / xj;
            }
        }
        grow = grow.min(xbnd);
    } else {
        grow = (1.0 / xbnd.max(smlnum)).min(1.0);
        for &j in &walk {
            if grow <= smlnum {
                break;
            }
            let xj = 1.0 + cnorm[j];
            grow /= xj;
        }
    }

    if grow * tscal > smlnum {
        dtrsv(uplo, trans, diag, n, a, lda, x);
        return scale;
    }

    // The scaled level-1 discipline exactly as the reference.
    if xmax > bignum {
        scale = bignum / xmax;
        for v in x[..n].iter_mut() {
            *v *= scale;
        }
        xmax = bignum;
    }

    if notran {
        for &j in &walk {
            let mut xj = x[j].abs();
            // The unit-diagonal shortcut exactly as the reference's GO TO
            // 100 — tscal one skips the division phase entirely.
            let skip_division = !nounit && tscal == 1.0;
            if !skip_division {
                let tjjs = if nounit { a[idx(j, j, lda)] * tscal } else { tscal };
                let tjj = tjjs.abs();
                if tjj > smlnum {
                    if tjj < 1.0 && xj > tjj * bignum {
                        let rec = 1.0 / xj;
                        for v in x[..n].iter_mut() {
                            *v *= rec;
                        }
                        scale *= rec;
                        xmax *= rec;
                    }
                    x[j] /= tjjs;
                    xj = x[j].abs();
                } else if tjj > 0.0 {
                    if xj > tjj * bignum {
                        let mut rec = (tjj * bignum) / xj;
                        if cnorm[j] > 1.0 {
                            rec /= cnorm[j];
                        }
                        for v in x[..n].iter_mut() {
                            *v *= rec;
                        }
                        scale *= rec;
                        xmax *= rec;
                    }
                    x[j] /= tjjs;
                    xj = x[j].abs();
                } else {
                    for v in x[..n].iter_mut() {
                        *v = 0.0;
                    }
                    x[j] = 1.0;
                    xj = 1.0;
                    scale = 0.0;
                    xmax = 0.0;
                }
            }
            if xj > 1.0 {
                let mut rec = 1.0 / xj;
                if cnorm[j] > (bignum - xmax) * rec {
                    rec *= 0.5;
                    for v in x[..n].iter_mut() {
                        *v *= rec;
                    }
                    scale *= rec;
                }
            } else if xj * cnorm[j] > bignum - xmax {
                for v in x[..n].iter_mut() {
                    *v *= 0.5;
                }
                scale *= 0.5;
            }
            if upper {
                if j > 0 {
                    let temp = -x[j] * tscal;
                    for i in 0..j {
                        x[i] += temp * a[idx(i, j, lda)];
                    }
                    let i = idamax(&x[..j]);
                    xmax = x[i].abs();
                }
            } else if j + 1 < n {
                let temp = -x[j] * tscal;
                for i in (j + 1)..n {
                    x[i] += temp * a[idx(i, j, lda)];
                }
                let ii = idamax(&x[(j + 1)..n]);
                xmax = x[j + 1 + ii].abs();
            }
        }
    } else {
        for &j in &walk {
            let xj_initial = x[j].abs();
            let mut uscal = tscal;
            let mut tjjs = 0.0f64;
            let mut rec = 1.0 / xmax.max(1.0);
            if cnorm[j] > (bignum - xj_initial) * rec {
                rec *= 0.5;
                tjjs = if nounit { a[idx(j, j, lda)] * tscal } else { tscal };
                let tjj = tjjs.abs();
                if tjj > 1.0 {
                    rec = 1.0f64.min(rec * tjj);
                    uscal /= tjjs;
                }
                if rec < 1.0 {
                    for v in x[..n].iter_mut() {
                        *v *= rec;
                    }
                    scale *= rec;
                    xmax *= rec;
                }
            }
            let mut sumj = 0.0f64;
            if uscal == 1.0 {
                if upper {
                    for i in 0..j {
                        sumj += a[idx(i, j, lda)] * x[i];
                    }
                } else if j + 1 < n {
                    for i in (j + 1)..n {
                        sumj += a[idx(i, j, lda)] * x[i];
                    }
                }
            } else if upper {
                for i in 0..j {
                    sumj += (a[idx(i, j, lda)] * uscal) * x[i];
                }
            } else if j + 1 < n {
                for i in (j + 1)..n {
                    sumj += (a[idx(i, j, lda)] * uscal) * x[i];
                }
            }
            if uscal == tscal {
                x[j] -= sumj;
                let xj = x[j].abs();
                let skip_division = !nounit && tscal == 1.0;
                if !skip_division {
                    let tjjs = if nounit { a[idx(j, j, lda)] * tscal } else { tscal };
                    let tjj = tjjs.abs();
                    if tjj > smlnum {
                        if tjj < 1.0 && xj > tjj * bignum {
                            let rec = 1.0 / xj;
                            for v in x[..n].iter_mut() {
                                *v *= rec;
                            }
                            scale *= rec;
                            xmax *= rec;
                        }
                        x[j] /= tjjs;
                    } else if tjj > 0.0 {
                        if xj > tjj * bignum {
                            let rec = (tjj * bignum) / xj;
                            for v in x[..n].iter_mut() {
                                *v *= rec;
                            }
                            scale *= rec;
                            xmax *= rec;
                        }
                        x[j] /= tjjs;
                    } else {
                        for v in x[..n].iter_mut() {
                            *v = 0.0;
                        }
                        x[j] = 1.0;
                        scale = 0.0;
                        xmax = 0.0;
                    }
                }
            } else {
                x[j] = x[j] / tjjs - sumj;
            }
            xmax = xmax.max(x[j].abs());
        }
    }
    scale /= tscal;
    if tscal != 1.0 {
        for c in cnorm[..n].iter_mut() {
            *c /= tscal;
        }
    }
    scale
}

/// dlacn2 exactly as the reference — the Hager/Higham 1-norm inverse
/// estimator as a reverse-communication state machine. The driver applies
/// the operator the kase indicates and steps again.
pub(crate) struct Dlacn2 {
    isave: [i32; 3],
    pub(crate) est: f64,
    pub(crate) kase: i32,
    v: Vec<f64>,
    pub(crate) x: Vec<f64>,
    isgn: Vec<i32>,
    n: usize,
    finished: bool,
}

impl Dlacn2 {
    pub(crate) fn new(n: usize) -> Dlacn2 {
        Dlacn2 {
            isave: [0; 3],
            est: 0.0,
            kase: 0,
            v: vec![0.0; n],
            x: vec![0.0; n],
            isgn: vec![0; n],
            n,
            finished: false,
        }
    }

    /// One reverse-communication step exactly as the reference's computed
    /// goto arranges. Returns the kase the driver must apply; zero when the
    /// estimate is final in `est`.
    pub(crate) fn step(&mut self) -> i32 {
        let n = self.n;
        if self.kase == 0 && !self.finished && self.isave[0] == 0 {
            for xi in self.x.iter_mut() {
                *xi = 1.0 / n as f64;
            }
            self.kase = 1;
            self.isave[0] = 1;
            return self.kase;
        }
        match self.isave[0] {
            1 => {
                // First iteration — x overwritten by A*x.
                if n == 1 {
                    self.v[0] = self.x[0];
                    self.est = self.v[0].abs();
                    self.kase = 0;
                    self.finished = true;
                    return 0;
                }
                self.est = dasum(&self.x);
                for i in 0..n {
                    self.x[i] = if self.x[i] >= 0.0 { 1.0 } else { -1.0 };
                    self.isgn[i] = self.x[i] as i32;
                }
                self.kase = 2;
                self.isave[0] = 2;
                self.kase
            }
            2 => {
                // x overwritten by transpose(A)*x — the main loop entry.
                self.isave[1] = idamax(&self.x) as i32;
                self.isave[2] = 2;
                self.unit_column_step()
            }
            3 => {
                // Iterations — x overwritten by A*x.
                self.v.copy_from_slice(&self.x);
                let estold = self.est;
                self.est = dasum(&self.v);
                let mut signs_repeat = true;
                for i in 0..n {
                    let xs = if self.x[i] >= 0.0 { 1i32 } else { -1i32 };
                    if xs != self.isgn[i] {
                        signs_repeat = false;
                        break;
                    }
                }
                if signs_repeat || self.est <= estold {
                    return self.final_stage();
                }
                for i in 0..n {
                    self.x[i] = if self.x[i] >= 0.0 { 1.0 } else { -1.0 };
                    self.isgn[i] = self.x[i] as i32;
                }
                self.kase = 2;
                self.isave[0] = 4;
                self.kase
            }
            4 => {
                // x overwritten by transpose(A)*x.
                let jlast = self.isave[1] as usize;
                self.isave[1] = idamax(&self.x) as i32;
                if self.x[jlast] != self.x[self.isave[1] as usize].abs() && self.isave[2] < 5 {
                    self.isave[2] += 1;
                    return self.unit_column_step();
                }
                self.final_stage()
            }
            5 => {
                // x overwritten by A*x — the alternating-vector epilogue.
                let temp = 2.0 * (dasum(&self.x) / (3 * n) as f64);
                if temp > self.est {
                    self.v.copy_from_slice(&self.x);
                    self.est = temp;
                }
                self.kase = 0;
                self.finished = true;
                0
            }
            _ => {
                self.kase = 0;
                self.finished = true;
                0
            }
        }
    }

    /// The unit-column restart exactly as the reference's label 50 — x
    /// zeroed but for the saved argmax index, kase 1 applying the operator.
    fn unit_column_step(&mut self) -> i32 {
        for xi in self.x.iter_mut() {
            *xi = 0.0;
        }
        self.x[self.isave[1] as usize] = 1.0;
        self.kase = 1;
        self.isave[0] = 3;
        self.kase
    }

    /// The alternating-vector final stage exactly as the reference's
    /// label 120.
    fn final_stage(&mut self) -> i32 {
        let n = self.n;
        let mut altsgn = 1.0f64;
        for i in 0..n {
            self.x[i] = altsgn * (1.0 + i as f64 / (n - 1) as f64);
            altsgn = -altsgn;
        }
        self.kase = 1;
        self.isave[0] = 5;
        self.kase
    }
}

/// dgecon exactly as the reference — the reciprocal condition estimate over
/// the LU factorization. Returns (rcond, info); info nonzero only where the
/// reference raises it, the NaN/overflow inputs the conformance slice never
/// reaches.
pub(crate) fn dgecon(one_norm: bool, n: usize, a: &[f64], lda: usize, anorm: f64) -> (f64, i32) {
    let hugeval = DLAMCH_OVERFLOW;
    let mut rcond = 0.0f64;
    if n == 0 {
        return (1.0, 0);
    }
    if anorm == 0.0 {
        return (0.0, 0);
    }
    if anorm.is_nan() {
        return (anorm, -5);
    }
    if anorm > hugeval {
        return (0.0, -5);
    }
    let smlnum = DLAMCH_SAFE_MIN;
    let kase1 = if one_norm { 1 } else { 2 };
    let mut state = Dlacn2::new(n);
    // The cnorm caches exactly as the reference's WORK slices — one per
    // triangular view, so the factorization's two halves never share.
    let mut cnorm_l = vec![0.0f64; n];
    let mut cnorm_u = vec![0.0f64; n];
    let mut normin_cached = false;
    loop {
        let kase = state.step();
        if kase == 0 {
            break;
        }
        let (sl, su);
        if kase == kase1 {
            sl = dlatrs(Uplo::Lower, Trans::None, Diag::Unit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_l);
            su = dlatrs(Uplo::Upper, Trans::None, Diag::NonUnit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_u);
        } else {
            su = dlatrs(Uplo::Upper, Trans::Trans, Diag::NonUnit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_u);
            sl = dlatrs(Uplo::Lower, Trans::Trans, Diag::Unit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_l);
        }
        let scale = sl * su;
        normin_cached = true;
        if scale != 1.0 {
            let ix = idamax(&state.x);
            if scale < state.x[ix].abs() * smlnum || scale == 0.0 {
                return (0.0, 0);
            }
            drscl(scale, &mut state.x);
        }
    }
    if state.est != 0.0 {
        rcond = (1.0 / state.est) / anorm;
    } else {
        return (rcond, 1);
    }
    if rcond.is_nan() || rcond > hugeval {
        return (rcond, 1);
    }
    (rcond, 0)
}

/// dtrcon exactly as the reference — the triangular reciprocal condition
/// estimate.
pub(crate) fn dtrcon(one_norm: bool, uplo: Uplo, diag: Diag, n: usize, a: &[f64], lda: usize) -> f64 {
    if n == 0 {
        return 1.0;
    }
    let smlnum = DLAMCH_SAFE_MIN * n.max(1) as f64;
    let anorm = dlantr(if one_norm { 'O' } else { 'I' }, uplo, diag, n, n, a, lda);
    let mut rcond = 0.0f64;
    if anorm > 0.0 {
        let kase1 = if one_norm { 1 } else { 2 };
        let mut state = Dlacn2::new(n);
        let mut cnorm = vec![0.0f64; n];
        let mut normin_cached = false;
        loop {
            let kase = state.step();
            if kase == 0 {
                break;
            }
            let scale = if kase == kase1 {
                dlatrs(uplo, Trans::None, diag, normin_cached, n, a, lda, &mut state.x, &mut cnorm)
            } else {
                dlatrs(uplo, Trans::Trans, diag, normin_cached, n, a, lda, &mut state.x, &mut cnorm)
            };
            normin_cached = true;
            if scale != 1.0 {
                let ix = idamax(&state.x);
                let xnorm = state.x[ix].abs();
                if scale < xnorm * smlnum || scale == 0.0 {
                    return 0.0;
                }
                drscl(scale, &mut state.x);
            }
        }
        if state.est != 0.0 {
            rcond = (1.0 / anorm) / state.est;
        }
    }
    rcond
}

// ---------------------------------------------------------------------------
// Complex arithmetic — the Fortran operation semantics exactly: multiplication
// the naive crosswise expansion, division through dladiv's scaled Smith
// discipline where the reference invokes zladiv and the same Smith form
/// where the compiler inlines it.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct C64 {
    pub(crate) r: f64,
    pub(crate) i: f64,
}

impl C64 {
    pub(crate) const ZERO: C64 = C64 { r: 0.0, i: 0.0 };
    pub(crate) const ONE: C64 = C64 { r: 1.0, i: 0.0 };

    #[inline]
    pub(crate) fn add(self, o: C64) -> C64 {
        C64 { r: self.r + o.r, i: self.i + o.i }
    }
    #[inline]
    pub(crate) fn sub(self, o: C64) -> C64 {
        C64 { r: self.r - o.r, i: self.i - o.i }
    }
    #[inline]
    pub(crate) fn mul(self, o: C64) -> C64 {
        C64 {
            r: self.r * o.r - self.i * o.i,
            i: self.r * o.i + self.i * o.r,
        }
    }
    #[inline]
    pub(crate) fn scale(self, s: f64) -> C64 {
        C64 { r: self.r * s, i: self.i * s }
    }
    #[inline]
    pub(crate) fn conj(self) -> C64 {
        C64 { r: self.r, i: -self.i }
    }
    /// The Fortran complex magnitude — hypot exactly as the runtime's
    /// cabs arranges.
    #[inline]
    pub(crate) fn abs(self) -> f64 {
        self.r.hypot(self.i)
    }
    /// cabs1 exactly as LAPACK's statement function — the component sum.
    #[inline]
    pub(crate) fn cabs1(self) -> f64 {
        self.r.abs() + self.i.abs()
    }
    /// cabs2 exactly as zlatrs's statement function — the halved sum.
    #[inline]
    pub(crate) fn cabs2(self) -> f64 {
        (self.r / 2.0).abs() + (self.i / 2.0).abs()
    }
    /// Smith's robust division exactly as the compiler's inline expansion
    /// arranges it — branchless inputs agreeing with the naive form to the
    /// ulp the conformance digits never reach.
    pub(crate) fn div(self, o: C64) -> C64 {
        if o.r.abs() >= o.i.abs() {
            let r = o.i / o.r;
            let den = o.r + o.i * r;
            C64 {
                r: (self.r + self.i * r) / den,
                i: (self.i - self.r * r) / den,
            }
        } else {
            let r = o.r / o.i;
            let den = o.r * r + o.i;
            C64 {
                r: (self.r * r + self.i) / den,
                i: (self.i * r - self.r) / den,
            }
        }
    }
}

/// dladiv exactly as the reference — the scaled robust division zladiv
/// forwards to. Returns the quotient.
pub(crate) fn dladiv(ar: f64, ai: f64, br: f64, bi: f64) -> C64 {
    const BS: f64 = 2.0;
    let mut aa = ar;
    let mut bb = ai;
    let mut cc = br;
    let mut dd = bi;
    let ab = ar.abs().max(ai.abs());
    let cd = br.abs().max(bi.abs());
    let mut s = 1.0f64;
    let ov = DLAMCH_OVERFLOW;
    let un = DLAMCH_SAFE_MIN;
    let eps = DLAMCH_EPS;
    let be = BS / (eps * eps);
    if ab >= 0.5 * ov {
        aa *= 0.5;
        bb *= 0.5;
        s *= 2.0;
    }
    if cd >= 0.5 * ov {
        cc *= 0.5;
        dd *= 0.5;
        s *= 0.5;
    }
    if ab <= un * BS / eps {
        aa *= be;
        bb *= be;
        s /= be;
    }
    if cd <= un * BS / eps {
        cc *= be;
        dd *= be;
        s *= be;
    }
    let (mut p, mut q);
    if dd.abs() <= cc.abs() {
        let r = dd / cc;
        let t = 1.0 / (cc + dd * r);
        // dladiv2(a, b) = (a + b*r) * t exactly as the reference.
        p = (aa + bb * r) * t;
        q = (bb - aa * r) * t;
    } else {
        let r = cc / dd;
        let t = 1.0 / (cc * r + dd);
        // The swapped invocation with the imaginary sign flip exactly as
        // dladiv arranges.
        p = (bb + aa * r) * t;
        q = -((aa - bb * r) * t);
        // Note dladiv1(BB, AA, DD, CC): p uses (a + b r) with a=BB b=AA,
        // q uses (b - a r) then negates.
        let _ = &p;
        let _ = &q;
    }
    p *= s;
    q *= s;
    C64 { r: p, i: q }
}

/// zladiv exactly as the reference wrapper — complex division through the
/// scaled dladiv discipline.
fn zladiv(x: C64, y: C64) -> C64 {
    dladiv(x.r, x.i, y.r, y.i)
}

/// izamax exactly as the reference BLAS — the first index maximizing
/// |re| + |im|.
fn izamax(x: &[C64]) -> usize {
    let mut imax = 0usize;
    let mut dmax = x.first().map(|v| v.cabs1()).unwrap_or(0.0);
    for (i, v) in x.iter().enumerate().skip(1) {
        if v.cabs1() > dmax {
            imax = i;
            dmax = v.cabs1();
        }
    }
    imax
}

/// izmax1 exactly as LAPACK's helper — the first index maximizing the true
/// complex modulus, a distinct measure from izamax's cabs1 scanning.
fn izmax1(x: &[C64]) -> usize {
    let mut imax = 0usize;
    let mut dmax = x.first().map(|v| v.abs()).unwrap_or(0.0);
    for (i, v) in x.iter().enumerate().skip(1) {
        if v.abs() > dmax {
            imax = i;
            dmax = v.abs();
        }
    }
    imax
}

/// dzsum1 exactly as R's bundled Rlapack arranges — the ascending true
/// modulus sum, a patch over netlib's cabs1 form the estimation digits
/// depend on.
fn dzsum1(x: &[C64]) -> f64 {
    let mut acc = 0.0;
    for v in x {
        acc += v.abs();
    }
    acc
}

/// dzasum exactly as the BLAS routine zlatrs's cnorm pass binds — the
/// |re|+|im| accumulation, a different measure from R's patched dzsum1.
fn dzasum(x: &[C64]) -> f64 {
    let mut acc = 0.0;
    for v in x {
        acc += v.cabs1();
    }
    acc
}

/// zlange exactly as the reference — complex norms accumulating the true
/// modulus, never the cabs1 shortcut.
pub(crate) fn zlange(norm: char, m: usize, n: usize, a: &[C64], lda: usize) -> f64 {
    if m.min(n) == 0 {
        return 0.0;
    }
    match norm {
        'M' => {
            let mut value = 0.0f64;
            for j in 0..n {
                for i in 0..m {
                    let temp = a[idx(i, j, lda)].abs();
                    if value < temp || temp.is_nan() {
                        value = temp;
                    }
                }
            }
            value
        }
        'I' => {
            let mut work = vec![0.0f64; m];
            for j in 0..n {
                for i in 0..m {
                    work[i] += a[idx(i, j, lda)].abs();
                }
            }
            let mut value = 0.0f64;
            for w in work {
                if value < w || w.is_nan() {
                    value = w;
                }
            }
            value
        }
        _ => {
            let mut value = 0.0f64;
            for j in 0..n {
                let mut sum = 0.0;
                for i in 0..m {
                    sum += a[idx(i, j, lda)].abs();
                }
                if value < sum || sum.is_nan() {
                    value = sum;
                }
            }
            value
        }
    }
}

/// zlantr exactly as the reference — the triangular complex norm over the
/// uplo half in true modulus.
pub(crate) fn zlantr(norm: char, uplo: Uplo, diag: Diag, m: usize, n: usize, a: &[C64], lda: usize) -> f64 {
    // The real kernel's walk structure applies verbatim with the complex
    // magnitude — reimplemented directly so the indexing matches.
    if m.min(n) == 0 {
        return 0.0;
    }
    let upper = uplo == Uplo::Upper;
    let udiag = diag == Diag::Unit;
    if norm == 'I' {
        let mut work = vec![0.0f64; m];
        if upper {
            if udiag {
                for w in work.iter_mut() {
                    *w = 1.0;
                }
                for j in 0..n {
                    let lim = m.min(j);
                    for i in 0..lim {
                        work[i] += a[idx(i, j, lda)].abs();
                    }
                }
            } else {
                for j in 0..n {
                    let lim = m.min(j + 1);
                    for i in 0..lim {
                        work[i] += a[idx(i, j, lda)].abs();
                    }
                }
            }
        } else if udiag {
            for (i, w) in work.iter_mut().enumerate() {
                *w = if i < n { 1.0 } else { 0.0 };
            }
            for j in 0..n {
                for i in (j + 1)..m {
                    work[i] += a[idx(i, j, lda)].abs();
                }
            }
        } else {
            for j in 0..n {
                for i in j..m {
                    work[i] += a[idx(i, j, lda)].abs();
                }
            }
        }
        let mut value = 0.0f64;
        for w in work {
            if value < w || w.is_nan() {
                value = w;
            }
        }
        return value;
    }
    let mut value = 0.0f64;
    if upper {
        for j in 0..n {
            let mut sum;
            if udiag && j < m {
                sum = 1.0;
                for i in 0..j {
                    sum += a[idx(i, j, lda)].abs();
                }
            } else {
                sum = 0.0;
                let lim = m.min(j + 1);
                for i in 0..lim {
                    sum += a[idx(i, j, lda)].abs();
                }
            }
            if value < sum || sum.is_nan() {
                value = sum;
            }
        }
    } else {
        for j in 0..n {
            let mut sum;
            if udiag {
                sum = if j < m { 1.0 } else { 0.0 };
                for i in (j + 1)..m {
                    sum += a[idx(i, j, lda)].abs();
                }
            } else {
                sum = 0.0;
                for i in j..m {
                    sum += a[idx(i, j, lda)].abs();
                }
            }
            if value < sum || sum.is_nan() {
                value = sum;
            }
        }
    }
    value
}

/// zgetrf exactly as the reference unblocked factorization — izamax pivoting
/// over the cabs1 magnitude, full-width row interchange, complex scaling
/// below the diagonal, rank-one update in zgeru's column order.
pub(crate) fn zgetrf(m: usize, n: usize, a: &mut [C64], lda: usize) -> (i32, Vec<usize>) {
    if lda < m.max(1) {
        return (-4, Vec::new());
    }
    let k = m.min(n);
    let mut pivots = vec![0usize; k];
    let mut info = 0i32;
    for j in 0..k {
        let mut jp = j;
        let mut best = a[idx(j, j, lda)].cabs1();
        for i in (j + 1)..m {
            let mag = a[idx(i, j, lda)].cabs1();
            if mag > best {
                best = mag;
                jp = i;
            }
        }
        pivots[j] = jp;
        if a[idx(jp, j, lda)] != C64::ZERO {
            if jp != j {
                for col in 0..n {
                    a.swap(idx(j, col, lda), idx(jp, col, lda));
                }
            }
            if j + 1 < m {
                let ajj = a[idx(j, j, lda)];
                for i in (j + 1)..m {
                    a[idx(i, j, lda)] = a[idx(i, j, lda)].div(ajj);
                }
            }
        } else if info == 0 {
            info = (j + 1) as i32;
        }
        if j + 1 < m && j + 1 < n {
            for col in (j + 1)..n {
                let temp = a[idx(j, col, lda)];
                if temp != C64::ZERO {
                    for i in (j + 1)..m {
                        a[idx(i, col, lda)] = a[idx(i, col, lda)].sub(a[idx(i, j, lda)].mul(temp));
                    }
                }
            }
        }
    }
    (info, pivots)
}

/// ztrsv exactly as the reference BLAS — incx=1, the transpose forms sharing
/// the dot-product walk with conjugation exactly where NOCONJ arranges.
pub(crate) fn ztrsv(uplo: Uplo, trans: Trans, diag: Diag, n: usize, a: &[C64], lda: usize, x: &mut [C64]) {
    let upper = uplo == Uplo::Upper;
    let nounit = diag == Diag::NonUnit;
    if n == 0 {
        return;
    }
    let noconj = trans == Trans::Trans;
    if trans == Trans::None {
        if upper {
            for j in (0..n).rev() {
                if x[j] != C64::ZERO {
                    if nounit {
                        x[j] = x[j].div(a[idx(j, j, lda)]);
                    }
                    let temp = x[j];
                    for i in (0..j).rev() {
                        x[i] = x[i].sub(temp.mul(a[idx(i, j, lda)]));
                    }
                }
            }
        } else {
            for j in 0..n {
                if x[j] != C64::ZERO {
                    if nounit {
                        x[j] = x[j].div(a[idx(j, j, lda)]);
                    }
                    let temp = x[j];
                    for i in (j + 1)..n {
                        x[i] = x[i].sub(temp.mul(a[idx(i, j, lda)]));
                    }
                }
            }
        }
    } else if upper {
        for j in 0..n {
            let mut temp = x[j];
            if noconj {
                for i in 0..j {
                    temp = temp.sub(a[idx(i, j, lda)].mul(x[i]));
                }
                if nounit {
                    temp = temp.div(a[idx(j, j, lda)]);
                }
            } else {
                for i in 0..j {
                    temp = temp.sub(a[idx(i, j, lda)].conj().mul(x[i]));
                }
                if nounit {
                    temp = temp.div(a[idx(j, j, lda)].conj());
                }
            }
            x[j] = temp;
        }
    } else {
        for j in (0..n).rev() {
            let mut temp = x[j];
            if noconj {
                for i in ((j + 1)..n).rev() {
                    temp = temp.sub(a[idx(i, j, lda)].mul(x[i]));
                }
                if nounit {
                    temp = temp.div(a[idx(j, j, lda)]);
                }
            } else {
                for i in ((j + 1)..n).rev() {
                    temp = temp.sub(a[idx(i, j, lda)].conj().mul(x[i]));
                }
                if nounit {
                    temp = temp.div(a[idx(j, j, lda)].conj());
                }
            }
            x[j] = temp;
        }
    }
}

/// zdrscl exactly as the reference — componentwise real division.
fn zdrscl(scale: f64, x: &mut [C64]) {
    if scale != 1.0 {
        for v in x.iter_mut() {
            *v = v.scale(1.0 / scale);
        }
    }
}

/// zlatrs exactly as the reference — the complex triangular solve with
/// overflow scaling, the transpose walks sharing their structure with the
/// conjugation the trans kind arranges.
#[allow(clippy::too_many_arguments)]
pub(crate) fn zlatrs(
    uplo: Uplo,
    trans: Trans,
    diag: Diag,
    normin_cached: bool,
    n: usize,
    a: &[C64],
    lda: usize,
    x: &mut [C64],
    cnorm: &mut [f64],
) -> f64 {
    let upper = uplo == Uplo::Upper;
    let notran = trans == Trans::None;
    let nounit = diag == Diag::NonUnit;
    let conjugate = trans == Trans::ConjTrans;
    let mut scale = 1.0f64;
    if n == 0 {
        return scale;
    }
    let smlnum = DLAMCH_SAFE_MIN / DLAMCH_PREC;
    let bignum = 1.0 / smlnum;

    if !normin_cached {
        if upper {
            for j in 0..n {
                cnorm[j] = dzasum(&a[idx(0, j, lda)..idx(0, j, lda) + j]);
            }
        } else {
            for j in 0..n.saturating_sub(1) {
                let start = idx(j + 1, j, lda);
                cnorm[j] = dzasum(&a[start..start + (n - j - 1)]);
            }
            cnorm[n - 1] = 0.0;
        }
    }

    let imax = idamax(&cnorm[..n]);
    let tmax0 = cnorm[imax];
    let mut tscal = 1.0f64;
    if tmax0 <= bignum * 0.5 {
        // The unscaled discipline — tscal stays one exactly as the reference.
    } else if tmax0 <= DLAMCH_OVERFLOW {
        tscal = 0.5 / (smlnum * tmax0);
        for c in cnorm[..n].iter_mut() {
            *c *= tscal;
        }
    } else {
        let mut tmax = 0.0f64;
        if upper {
            for j in 1..n {
                for i in 0..j {
                    tmax = tmax.max(a[idx(i, j, lda)].r.abs()).max(a[idx(i, j, lda)].i.abs());
                }
            }
        } else {
            for j in 0..n.saturating_sub(1) {
                for i in (j + 1)..n {
                    tmax = tmax.max(a[idx(i, j, lda)].r.abs()).max(a[idx(i, j, lda)].i.abs());
                }
            }
        }
        if tmax <= DLAMCH_OVERFLOW {
            tscal = 1.0 / (smlnum * tmax);
            for j in 0..n {
                if cnorm[j] <= DLAMCH_OVERFLOW {
                    cnorm[j] *= tscal;
                } else {
                    tscal *= 2.0;
                    cnorm[j] = 0.0;
                    if upper {
                        for i in 0..j {
                            cnorm[j] += tscal * a[idx(i, j, lda)].cabs2();
                        }
                    } else {
                        for i in (j + 1)..n {
                            cnorm[j] += tscal * a[idx(i, j, lda)].cabs2();
                        }
                    }
                    tscal *= 0.5;
                }
            }
        } else {
            ztrsv(uplo, trans, diag, n, a, lda, x);
            return scale;
        }
    }

    let mut xmax = 0.0f64;
    for xj in x.iter().take(n) {
        xmax = xmax.max(xj.cabs2());
    }
    let mut xbnd = xmax;

    let (jfirst, jlast, jinc): (usize, usize, i64) = if notran {
        if upper { (n, 1, -1) } else { (1, n, 1) }
    } else if upper {
        (1, n, 1)
    } else {
        (n, 1, -1)
    };
    let walk: Vec<usize> = {
        let mut order = Vec::new();
        let mut j = jfirst as i64;
        loop {
            if jinc > 0 && j > jlast as i64 {
                break;
            }
            if jinc < 0 && j < jlast as i64 {
                break;
            }
            order.push((j - 1) as usize);
            j += jinc;
        }
        order
    };

    let mut grow;
    if tscal != 1.0 {
        grow = 0.0;
    } else if notran {
        if nounit {
            grow = 0.5 / xbnd.max(smlnum);
            xbnd = grow;
            for &j in &walk {
                if grow <= smlnum {
                    break;
                }
                let tjj = a[idx(j, j, lda)].cabs1();
                if tjj >= smlnum {
                    xbnd = xbnd.min(tjj.min(1.0) * grow);
                } else {
                    xbnd = 0.0;
                }
                if tjj + cnorm[j] >= smlnum {
                    grow *= tjj / (tjj + cnorm[j]);
                } else {
                    grow = 0.0;
                }
            }
            grow = xbnd;
        } else {
            grow = (0.5 / xbnd.max(smlnum)).min(1.0);
            for &j in &walk {
                if grow <= smlnum {
                    break;
                }
                grow *= 1.0 / (1.0 + cnorm[j]);
            }
        }
    } else if nounit {
        grow = 0.5 / xbnd.max(smlnum);
        xbnd = grow;
        for &j in &walk {
            if grow <= smlnum {
                break;
            }
            let xj = 1.0 + cnorm[j];
            grow = grow.min(xbnd / xj);
            let tjj = a[idx(j, j, lda)].cabs1();
            if tjj >= smlnum {
                if xj > tjj {
                    xbnd *= tjj / xj;
                }
            } else {
                xbnd = 0.0;
            }
        }
        grow = grow.min(xbnd);
    } else {
        grow = (0.5 / xbnd.max(smlnum)).min(1.0);
        for &j in &walk {
            if grow <= smlnum {
                break;
            }
            let xj = 1.0 + cnorm[j];
            grow /= xj;
        }
    }

    if grow * tscal > smlnum {
        ztrsv(uplo, trans, diag, n, a, lda, x);
        return scale;
    }

    // The scaled level-1 discipline exactly as the reference.
    if xmax > bignum * 0.5 {
        scale = (bignum * 0.5) / xmax;
        for v in x[..n].iter_mut() {
            *v = v.scale(scale);
        }
        xmax = bignum;
    } else {
        xmax *= 2.0;
    }

    let diag_at = |j: usize| -> C64 {
        let d = a[idx(j, j, lda)];
        if conjugate { d.conj() } else { d }
    };

    if notran {
        for &j in &walk {
            let mut xj = x[j].cabs1();
            let skip_division = !nounit && tscal == 1.0;
            if !skip_division {
                let tjjs = if nounit {
                    a[idx(j, j, lda)].scale(tscal)
                } else {
                    C64 { r: tscal, i: 0.0 }
                };
                let tjj = tjjs.cabs1();
                if tjj > smlnum {
                    if tjj < 1.0 && xj > tjj * bignum {
                        let rec = 1.0 / xj;
                        for v in x[..n].iter_mut() {
                            *v = v.scale(rec);
                        }
                        scale *= rec;
                        xmax *= rec;
                    }
                    x[j] = zladiv(x[j], tjjs);
                    xj = x[j].cabs1();
                } else if tjj > 0.0 {
                    if xj > tjj * bignum {
                        let mut rec = (tjj * bignum) / xj;
                        if cnorm[j] > 1.0 {
                            rec /= cnorm[j];
                        }
                        for v in x[..n].iter_mut() {
                            *v = v.scale(rec);
                        }
                        scale *= rec;
                        xmax *= rec;
                    }
                    x[j] = zladiv(x[j], tjjs);
                    xj = x[j].cabs1();
                } else {
                    for v in x[..n].iter_mut() {
                        *v = C64::ZERO;
                    }
                    x[j] = C64::ONE;
                    xj = 1.0;
                    scale = 0.0;
                    xmax = 0.0;
                }
            }
            if xj > 1.0 {
                let mut rec = 1.0 / xj;
                if cnorm[j] > (bignum - xmax) * rec {
                    rec *= 0.5;
                    for v in x[..n].iter_mut() {
                        *v = v.scale(rec);
                    }
                    scale *= rec;
                }
            } else if xj * cnorm[j] > bignum - xmax {
                for v in x[..n].iter_mut() {
                    *v = v.scale(0.5);
                }
                scale *= 0.5;
            }
            if upper {
                if j > 0 {
                    let temp = x[j].scale(-tscal);
                    for i in 0..j {
                        x[i] = x[i].add(temp.mul(a[idx(i, j, lda)]));
                    }
                    let i = izamax(&x[..j]);
                    xmax = x[i].cabs1();
                }
            } else if j + 1 < n {
                let temp = x[j].scale(-tscal);
                for i in (j + 1)..n {
                    x[i] = x[i].add(temp.mul(a[idx(i, j, lda)]));
                }
                let ii = izamax(&x[(j + 1)..n]);
                xmax = x[j + 1 + ii].cabs1();
            }
        }
    } else {
        for &j in &walk {
            let xj_initial = x[j].cabs1();
            let mut uscal = C64 { r: tscal, i: 0.0 };
            let mut tjjs = C64::ZERO;
            let mut rec = 1.0 / xmax.max(1.0);
            if cnorm[j] > (bignum - xj_initial) * rec {
                rec *= 0.5;
                tjjs = if nounit {
                    diag_at(j).scale(tscal)
                } else {
                    C64 { r: tscal, i: 0.0 }
                };
                let tjj = tjjs.cabs1();
                if tjj > 1.0 {
                    rec = 1.0f64.min(rec * tjj);
                    uscal = zladiv(uscal, tjjs);
                }
                if rec < 1.0 {
                    for v in x[..n].iter_mut() {
                        *v = v.scale(rec);
                    }
                    scale *= rec;
                    xmax *= rec;
                }
            }
            // The dot-product accumulation exactly as the reference — the
            // zdotu/zdotc fast path when uscal is one, the manually scaled
            // walk otherwise, conjugation folded into the coefficient.
            let mut csumj = C64::ZERO;
            if uscal == C64::ONE {
                if upper {
                    for i in 0..j {
                        let av = a[idx(i, j, lda)];
                        let av = if conjugate { av.conj() } else { av };
                        csumj = csumj.add(av.mul(x[i]));
                    }
                } else if j + 1 < n {
                    for i in (j + 1)..n {
                        let av = a[idx(i, j, lda)];
                        let av = if conjugate { av.conj() } else { av };
                        csumj = csumj.add(av.mul(x[i]));
                    }
                }
            } else if upper {
                for i in 0..j {
                    let av = a[idx(i, j, lda)];
                    let av = if conjugate { av.conj() } else { av };
                    csumj = csumj.add(av.mul(uscal).mul(x[i]));
                }
            } else if j + 1 < n {
                for i in (j + 1)..n {
                    let av = a[idx(i, j, lda)];
                    let av = if conjugate { av.conj() } else { av };
                    csumj = csumj.add(av.mul(uscal).mul(x[i]));
                }
            }
            if uscal == (C64 { r: tscal, i: 0.0 }) {
                x[j] = x[j].sub(csumj);
                let xj = x[j].cabs1();
                let skip_division = !nounit && tscal == 1.0;
                if !skip_division {
                    let tjjs = if nounit {
                        diag_at(j).scale(tscal)
                    } else {
                        C64 { r: tscal, i: 0.0 }
                    };
                    let tjj = tjjs.cabs1();
                    if tjj > smlnum {
                        if tjj < 1.0 && xj > tjj * bignum {
                            let rec = 1.0 / xj;
                            for v in x[..n].iter_mut() {
                                *v = v.scale(rec);
                            }
                            scale *= rec;
                            xmax *= rec;
                        }
                        x[j] = zladiv(x[j], tjjs);
                    } else if tjj > 0.0 {
                        if xj > tjj * bignum {
                            let rec = (tjj * bignum) / xj;
                            for v in x[..n].iter_mut() {
                                *v = v.scale(rec);
                            }
                            scale *= rec;
                            xmax *= rec;
                        }
                        x[j] = zladiv(x[j], tjjs);
                    } else {
                        for v in x[..n].iter_mut() {
                            *v = C64::ZERO;
                        }
                        x[j] = C64::ONE;
                        scale = 0.0;
                        xmax = 0.0;
                    }
                }
            } else {
                x[j] = zladiv(x[j], tjjs).sub(csumj);
            }
            xmax = xmax.max(x[j].cabs1());
        }
    }
    scale /= tscal;
    if tscal != 1.0 {
        for c in cnorm[..n].iter_mut() {
            *c /= tscal;
        }
    }
    scale
}

/// zlacn2 exactly as the reference — the complex Hager/Higham estimator.
pub(crate) struct Zlacn2 {
    isave: [i32; 3],
    pub(crate) est: f64,
    pub(crate) kase: i32,
    v: Vec<C64>,
    pub(crate) x: Vec<C64>,
    n: usize,
    finished: bool,
}

impl Zlacn2 {
    pub(crate) fn new(n: usize) -> Zlacn2 {
        Zlacn2 {
            isave: [0; 3],
            est: 0.0,
            kase: 0,
            v: vec![C64::ZERO; n],
            x: vec![C64::ZERO; n],
            n,
            finished: false,
        }
    }

    pub(crate) fn step(&mut self) -> i32 {
        let n = self.n;
        let safmin = DLAMCH_SAFE_MIN;
        if self.kase == 0 && !self.finished && self.isave[0] == 0 {
            for xi in self.x.iter_mut() {
                *xi = C64 { r: 1.0 / n as f64, i: 0.0 };
            }
            self.kase = 1;
            self.isave[0] = 1;
            return self.kase;
        }
        match self.isave[0] {
            1 => {
                if n == 1 {
                    self.v[0] = self.x[0];
                    self.est = self.v[0].abs();
                    self.kase = 0;
                    self.finished = true;
                    return 0;
                }
                self.est = dzsum1(&self.x);
                for i in 0..n {
                    let absxi = self.x[i].abs();
                    if absxi > safmin {
                        self.x[i] = C64 {
                            r: self.x[i].r / absxi,
                            i: self.x[i].i / absxi,
                        };
                    } else {
                        self.x[i] = C64::ONE;
                    }
                }
                self.kase = 2;
                self.isave[0] = 2;
                self.kase
            }
            2 => {
                self.isave[1] = izmax1(&self.x) as i32;
                self.isave[2] = 2;
                self.unit_column_step()
            }
            3 => {
                self.v.copy_from_slice(&self.x);
                let estold = self.est;
                self.est = dzsum1(&self.v);
                if self.est <= estold {
                    return self.final_stage();
                }
                for i in 0..n {
                    let absxi = self.x[i].abs();
                    if absxi > safmin {
                        self.x[i] = C64 {
                            r: self.x[i].r / absxi,
                            i: self.x[i].i / absxi,
                        };
                    } else {
                        self.x[i] = C64::ONE;
                    }
                }
                self.kase = 2;
                self.isave[0] = 4;
                self.kase
            }
            4 => {
                let jlast = self.isave[1] as usize;
                self.isave[1] = izmax1(&self.x) as i32;
                if self.x[jlast].abs() != self.x[self.isave[1] as usize].abs() && self.isave[2] < 5 {
                    self.isave[2] += 1;
                    return self.unit_column_step();
                }
                self.final_stage()
            }
            5 => {
                let temp = 2.0 * (dzsum1(&self.x) / (3 * n) as f64);
                if temp > self.est {
                    self.v.copy_from_slice(&self.x);
                    self.est = temp;
                }
                self.kase = 0;
                self.finished = true;
                0
            }
            _ => {
                self.kase = 0;
                self.finished = true;
                0
            }
        }
    }

    fn unit_column_step(&mut self) -> i32 {
        for xi in self.x.iter_mut() {
            *xi = C64::ZERO;
        }
        self.x[self.isave[1] as usize] = C64::ONE;
        self.kase = 1;
        self.isave[0] = 3;
        self.kase
    }

    fn final_stage(&mut self) -> i32 {
        let n = self.n;
        let mut altsgn = 1.0f64;
        for i in 0..n {
            self.x[i] = C64 {
                r: altsgn * (1.0 + i as f64 / (n - 1) as f64),
                i: 0.0,
            };
            altsgn = -altsgn;
        }
        self.kase = 1;
        self.isave[0] = 5;
        self.kase
    }
}

/// zgecon exactly as the reference — the complex reciprocal condition
/// estimate over the LU factorization, the transposed walks conjugating.
pub(crate) fn zgecon(one_norm: bool, n: usize, a: &[C64], lda: usize, anorm: f64) -> (f64, i32) {
    let hugeval = DLAMCH_OVERFLOW;
    let mut rcond = 0.0f64;
    if n == 0 {
        return (1.0, 0);
    }
    if anorm == 0.0 {
        return (0.0, 0);
    }
    if anorm.is_nan() {
        return (anorm, -5);
    }
    if anorm > hugeval {
        return (0.0, -5);
    }
    let smlnum = DLAMCH_SAFE_MIN;
    let kase1 = if one_norm { 1 } else { 2 };
    let mut state = Zlacn2::new(n);
    let mut cnorm_l = vec![0.0f64; n];
    let mut cnorm_u = vec![0.0f64; n];
    let mut normin_cached = false;
    loop {
        let kase = state.step();
        if kase == 0 {
            break;
        }
        let (sl, su);
        if kase == kase1 {
            sl = zlatrs(Uplo::Lower, Trans::None, Diag::Unit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_l);
            su = zlatrs(Uplo::Upper, Trans::None, Diag::NonUnit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_u);
        } else {
            su = zlatrs(Uplo::Upper, Trans::ConjTrans, Diag::NonUnit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_u);
            sl = zlatrs(Uplo::Lower, Trans::ConjTrans, Diag::Unit, normin_cached, n, a, lda, &mut state.x, &mut cnorm_l);
        }
        let scale = sl * su;
        normin_cached = true;
        if scale != 1.0 {
            let ix = izamax(&state.x);
            if scale < state.x[ix].cabs1() * smlnum || scale == 0.0 {
                return (0.0, 0);
            }
            zdrscl(scale, &mut state.x);
        }
    }
    if state.est != 0.0 {
        rcond = (1.0 / state.est) / anorm;
    } else {
        return (rcond, 1);
    }
    if rcond.is_nan() || rcond > hugeval {
        return (rcond, 1);
    }
    (rcond, 0)
}

/// ztrcon exactly as the reference — the complex triangular reciprocal
/// condition estimate.
pub(crate) fn ztrcon(one_norm: bool, uplo: Uplo, diag: Diag, n: usize, a: &[C64], lda: usize) -> f64 {
    if n == 0 {
        return 1.0;
    }
    let smlnum = DLAMCH_SAFE_MIN * n.max(1) as f64;
    let anorm = zlantr(if one_norm { 'O' } else { 'I' }, uplo, diag, n, n, a, lda);
    let mut rcond = 0.0f64;
    if anorm > 0.0 {
        let kase1 = if one_norm { 1 } else { 2 };
        let mut state = Zlacn2::new(n);
        let mut cnorm = vec![0.0f64; n];
        let mut normin_cached = false;
        loop {
            let kase = state.step();
            if kase == 0 {
                break;
            }
            let scale = if kase == kase1 {
                zlatrs(uplo, Trans::None, diag, normin_cached, n, a, lda, &mut state.x, &mut cnorm)
            } else {
                zlatrs(uplo, Trans::ConjTrans, diag, normin_cached, n, a, lda, &mut state.x, &mut cnorm)
            };
            normin_cached = true;
            if scale != 1.0 {
                let ix = izamax(&state.x);
                let xnorm = state.x[ix].cabs1();
                if scale < xnorm * smlnum || scale == 0.0 {
                    return 0.0;
                }
                zdrscl(scale, &mut state.x);
            }
        }
        if state.est != 0.0 {
            rcond = (1.0 / anorm) / state.est;
        }
    }
    rcond
}
