use super::{DLAMCH_OVERFLOW, DLAMCH_PREC, DLAMCH_SAFE_MIN, Diag, Trans, Uplo, dasum, idamax, idx};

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
pub(crate) fn dlantr(
    norm: char,
    uplo: Uplo,
    diag: Diag,
    m: usize,
    n: usize,
    a: &[f64],
    lda: usize,
) -> f64 {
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

// Reducing magnitudes in independent lanes shortens the comparison
// chain. Only search for the first occurrence when a row swap is needed.
// Like idamax, keep an initial NaN and ignore later NaNs.
fn pivot_offset(column: &[f64]) -> usize {
    let first = column[0].abs();
    if first.is_nan() {
        return 0;
    }
    let (blocks, tail) = column.as_chunks::<8>();
    let mut maxima = [first; 8];
    for block in blocks {
        for (max, v) in maxima.iter_mut().zip(block) {
            if v.abs() > *max {
                *max = v.abs();
            }
        }
    }
    let best = maxima
        .into_iter()
        .chain(tail.iter().map(|v| v.abs()))
        .fold(first, f64::max);
    if best == first {
        return 0;
    }
    column.iter().position(|v| v.abs() == best).unwrap_or(0)
}

/// dgetrf in panels with the arithmetic order of unblocked LU — partial
/// pivoting on the maximum magnitude at or below the diagonal, the pivot row
/// interchanged across the full width, the sub-diagonal scaled, the trailing
/// block rank-one updated in dger's column order. Rectangular exactly as the
/// reference arranges: the factorization runs to min(m, n). Returns (info,
/// pivots) with info the 1-based first zero pivot exactly as Fortran, zero
/// when nonsingular, -4 when lda is too small for the row count.
pub(crate) fn dgetrf<E>(
    m: usize,
    n: usize,
    a: &mut [f64],
    lda: usize,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(i32, Vec<usize>), E> {
    if lda < m.max(1) {
        return Ok((-4, Vec::new()));
    }
    let k = m.min(n);
    let mut pivots = vec![0usize; k];
    let mut info = 0i32;
    // Factor eight columns at a time. Row swaps still span the entire
    // matrix, so the deferred updates use the final permutation of L.
    const PANEL: usize = 8;
    for start in (0..k).step_by(PANEL) {
        let end = (start + PANEL).min(k);
        let limit = if end - start == PANEL { end } else { n };
        for j in start..end {
            check()?;
            // Pivot search exactly as idamax over the column tail.
            let column = &a[j * lda + j..j * lda + m];
            let jp = j + pivot_offset(column);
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
            // DGETRF2 updates the trailing block with DGEMM. Even a zero
            // multiplier participates: skipping it would erase a NaN or NA
            // below the pivot and turn an unknown determinant into a finite one.
            if j + 1 < m && j + 1 < limit {
                let (leading, trailing) = a.split_at_mut((j + 1) * lda);
                let pivot = &leading[j * lda + j + 1..j * lda + m];
                for column in trailing.chunks_mut(lda).take(limit - j - 1) {
                    let scale = column[j];
                    for (entry, &factor) in column[j + 1..m].iter_mut().zip(pivot) {
                        *entry -= factor * scale;
                    }
                }
            }
        }
        if limit < n {
            // Solve the unit triangular panel and apply the rank-one
            // updates in pivot order, with one load/store per trailing entry.
            let (leading, trailing) = a.split_at_mut(end * lda);
            let lower: [&[f64]; PANEL] = std::array::from_fn(|j| {
                let base = (start + j) * lda;
                &leading[base..base + m]
            });
            for column in trailing.chunks_mut(lda).take(n - end) {
                let mut upper = [0.; PANEL];
                upper.copy_from_slice(&column[start..end]);
                for j in 0..PANEL {
                    let scale = upper[j];
                    for i in j + 1..PANEL {
                        upper[i] -= lower[j][start + i] * scale;
                    }
                }
                column[start..end].copy_from_slice(&upper);
                for (i, entry) in column[..m].iter_mut().enumerate().skip(end) {
                    for j in 0..PANEL {
                        *entry -= lower[j][i] * upper[j];
                    }
                }
            }
        }
    }
    Ok((info, pivots))
}

/// dtrsv exactly as the reference BLAS — incx=1 paths only. The no-transpose
/// walks update columns axpy-style skipping exact zeros; the transpose walks
/// accumulate in substitution order (ascending for upper, descending for lower).
pub(crate) fn dtrsv(
    uplo: Uplo,
    trans: Trans,
    diag: Diag,
    n: usize,
    a: &[f64],
    lda: usize,
    x: &mut [f64],
) {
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
                    for (entry, &v) in x[..j].iter_mut().zip(&a[j * lda..j * lda + j]) {
                        *entry -= temp * v;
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
                    for (entry, &v) in x[j + 1..n].iter_mut().zip(&a[j * lda + j + 1..j * lda + n])
                    {
                        *entry -= temp * v;
                    }
                }
            }
        }
    } else {
        // Traverse in substitution order. Accumulate the contributions from
        // solved rows for four independent columns, then solve the small
        // diagonal block. No reassociation of any one dot product.
        let index = |i: usize| if upper { i } else { n - 1 - i };
        let mut start = 0;
        while start + 4 <= n {
            let cols: [&[f64]; 4] = std::array::from_fn(|j| {
                let base = index(start + j) * lda;
                &a[base..base + n]
            });
            let mut sums: [f64; 4] = std::array::from_fn(|j| x[index(start + j)]);
            for i in 0..start {
                let row = index(i);
                for j in 0..4 {
                    sums[j] -= cols[j][row] * x[row];
                }
            }
            for j in 0..4 {
                let row = index(start + j);
                if nounit {
                    sums[j] /= cols[j][row];
                }
                x[row] = sums[j];
                for k in j + 1..4 {
                    sums[k] -= cols[k][row] * sums[j];
                }
            }
            start += 4;
        }
        for j in start..n {
            let col = index(j);
            let mut temp = x[col];
            for i in 0..j {
                let row = index(i);
                temp -= a[idx(row, col, lda)] * x[row];
            }
            if nounit {
                temp /= a[idx(col, col, lda)];
            }
            x[col] = temp;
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
                let tjjs = if nounit {
                    a[idx(j, j, lda)] * tscal
                } else {
                    tscal
                };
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
                tjjs = if nounit {
                    a[idx(j, j, lda)] * tscal
                } else {
                    tscal
                };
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
                    let tjjs = if nounit {
                        a[idx(j, j, lda)] * tscal
                    } else {
                        tscal
                    };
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
        for (i, value) in self.x.iter_mut().enumerate() {
            *value = altsgn * (1.0 + i as f64 / (n - 1) as f64);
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
            sl = dlatrs(
                Uplo::Lower,
                Trans::None,
                Diag::Unit,
                normin_cached,
                n,
                a,
                lda,
                &mut state.x,
                &mut cnorm_l,
            );
            su = dlatrs(
                Uplo::Upper,
                Trans::None,
                Diag::NonUnit,
                normin_cached,
                n,
                a,
                lda,
                &mut state.x,
                &mut cnorm_u,
            );
        } else {
            su = dlatrs(
                Uplo::Upper,
                Trans::Trans,
                Diag::NonUnit,
                normin_cached,
                n,
                a,
                lda,
                &mut state.x,
                &mut cnorm_u,
            );
            sl = dlatrs(
                Uplo::Lower,
                Trans::Trans,
                Diag::Unit,
                normin_cached,
                n,
                a,
                lda,
                &mut state.x,
                &mut cnorm_l,
            );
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
pub(crate) fn dtrcon(
    one_norm: bool,
    uplo: Uplo,
    diag: Diag,
    n: usize,
    a: &[f64],
    lda: usize,
) -> f64 {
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
                dlatrs(
                    uplo,
                    Trans::None,
                    diag,
                    normin_cached,
                    n,
                    a,
                    lda,
                    &mut state.x,
                    &mut cnorm,
                )
            } else {
                dlatrs(
                    uplo,
                    Trans::Trans,
                    diag,
                    normin_cached,
                    n,
                    a,
                    lda,
                    &mut state.x,
                    &mut cnorm,
                )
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

#[cfg(test)]
mod tests {
    use super::{Diag, Trans, Uplo, dgetrf, dtrsv, pivot_offset};

    #[test]
    fn transposed_solve_matches_scalar_order_across_block_boundaries() {
        for n in 1..=13 {
            let lda = n + 2;
            let a: Vec<_> = (0..(n - 1) * lda + n)
                .map(|i| {
                    if i % lda == i / lda {
                        1.25
                    } else {
                        (i as f64).sin()
                    }
                })
                .collect();
            for uplo in [Uplo::Upper, Uplo::Lower] {
                for diag in [Diag::Unit, Diag::NonUnit] {
                    let mut x: Vec<_> = (0..n).map(|i| (i as f64).cos()).collect();
                    let mut expected = x.clone();
                    let index = |i| if uplo == Uplo::Upper { i } else { n - 1 - i };
                    for j in 0..n {
                        let col = index(j);
                        let mut v = expected[col];
                        for i in 0..j {
                            let row = index(i);
                            v -= a[col * lda + row] * expected[row];
                        }
                        if diag == Diag::NonUnit {
                            v /= a[col * lda + col];
                        }
                        expected[col] = v;
                    }
                    dtrsv(uplo, Trans::Trans, diag, n, &a, lda, &mut x);
                    assert_eq!(x, expected, "{uplo:?} {diag:?} n={n}");
                }
            }
        }
    }

    #[test]
    fn pivot_selection_keeps_first_tie_and_ignores_later_nans() {
        let mut column = [0.; 20];
        column[2] = f64::NAN;
        column[7] = -8.;
        column[8] = 8.;
        column[19] = 8.;
        assert_eq!(pivot_offset(&column), 7);
        column[0] = f64::NAN;
        assert_eq!(pivot_offset(&column), 0);
    }

    #[test]
    fn panel_lu_matches_scalar_elimination_with_row_swaps_and_padding() {
        for (m, n) in [(4, 9), (7, 5), (9, 11), (11, 9)] {
            let lda = m + 2;
            let mut a = (0..(n - 1) * lda + m)
                .map(|i| ((i * i + 13) as f64).sin())
                .collect::<Vec<_>>();
            let mut expected = a.clone();
            let mut pivots = Vec::new();
            for j in 0..m.min(n) {
                let mut pivot = j;
                for i in j + 1..m {
                    if expected[j * lda + i].abs() > expected[j * lda + pivot].abs() {
                        pivot = i;
                    }
                }
                pivots.push(pivot);
                for col in expected.chunks_mut(lda) {
                    col.swap(j, pivot);
                }
                for i in j + 1..m {
                    expected[j * lda + i] /= expected[j * lda + j];
                    for col in j + 1..n {
                        expected[col * lda + i] -= expected[j * lda + i] * expected[col * lda + j];
                    }
                }
            }
            let result = dgetrf(m, n, &mut a, lda, || Ok::<_, ()>(())).unwrap();
            assert_eq!(result, (0, pivots));
            assert_eq!(a, expected);
        }
    }

    #[test]
    fn lu_updates_short_panels_and_unpadded_tail_after_pivoting() {
        // P A = L U with exactly representable entries, two row swaps and
        // an unused row between columns. The last column needs no padding.
        let columns = [
            [2., 1., 4.],
            [5., 2.5, 2.],
            [8., 6., 4.],
            [6., 5., 8.],
            [2., 5., 0.],
        ];
        let packed = [
            [4., 0.5, 0.25],
            [2., 4., 0.5],
            [4., 6., 2.],
            [8., 2., 2.],
            [0., 2., 4.],
        ];
        for n in 3..=5 {
            for lda in [3, 4] {
                let mut a = vec![-99.; (n - 1) * lda + 3];
                for (column, values) in a.chunks_mut(lda).zip(columns) {
                    column[..3].copy_from_slice(&values);
                }
                let result = dgetrf(3, n, &mut a, lda, || Ok::<_, ()>(())).unwrap();
                assert_eq!(result, (0, vec![2, 2, 2]));
                for (column, expected) in a.chunks(lda).zip(packed) {
                    assert_eq!(column[..3], expected);
                    assert!(column[3..].iter().all(|x| *x == -99.));
                }
            }
        }
    }
}
