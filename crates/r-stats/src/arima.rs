//! GNU's arima.c cores transliterated verbatim — the getQ0 initial
//! covariance through the Givens-rotation solver, the Kalman filter
//! recursion, and the partrans/invpartrans parameter transforms. The
//! 0-based C indexing converts mechanically exactly as the original
//! arithmetic arranges.

// The transliteration keeps the C loop and signature shapes deliberately —
// index arithmetic and parameter lists mirror the reference exactly.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use r_core::object::NA_REAL_BITS;

/// GNU's inclu2 exactly — the Givens-rotation update absorbing one row
/// into the triangular factorization.
fn inclu2(
    np: usize,
    xnext: &[f64],
    xrow: &mut [f64],
    ynext: &mut f64,
    d: &mut [f64],
    rbar: &mut [f64],
    thetab: &mut [f64],
) {
    xrow[..np].copy_from_slice(&xnext[..np]);
    let mut ithisr = 0usize;
    for i in 0..np {
        if xrow[i] != 0.0 {
            let xi = xrow[i];
            let di = d[i];
            let dpi = di + xi * xi;
            d[i] = dpi;
            let cbar = di / dpi;
            let sbar = xi / dpi;
            for k in (i + 1)..np {
                let xk = xrow[k];
                let rbthis = rbar[ithisr];
                xrow[k] = xk - xi * rbthis;
                rbar[ithisr] = cbar * rbthis + sbar * xk;
                ithisr += 1;
            }
            let xk = *ynext;
            *ynext = xk - xi * thetab[i];
            thetab[i] = cbar * thetab[i] + sbar * xk;
            if di == 0.0 {
                return;
            }
        } else {
            ithisr = ithisr + np - i - 1;
        }
    }
}

/// GNU's getQ0 exactly — the initial state covariance for the ARMA
/// state space through the structured-system solve.
pub fn get_q0(phi: &[f64], theta: &[f64]) -> Vec<f64> {
    let p = phi.len();
    let q = theta.len();
    let r = p.max(q + 1);
    let np = r * (r + 1) / 2;
    let nrbar = np * (np - 1) / 2;
    // V: the vec'd upper triangle of the MA covariance exactly as the
    // theta lattice arranges.
    let mut v = vec![0.0f64; np];
    let mut ind = 0usize;
    for j in 0..r {
        let vj = if j == 0 {
            1.0
        } else if j - 1 < q {
            theta[j - 1]
        } else {
            0.0
        };
        for i in j..r {
            let vi = if i == 0 {
                1.0
            } else if i - 1 < q {
                theta[i - 1]
            } else {
                0.0
            };
            v[ind] = vi * vj;
            ind += 1;
        }
    }
    // P in vec form exactly as the C arranges — expanded into the full
    // r×r matrix at the end.
    let mut p_vec = vec![0.0f64; np];
    if r == 1 {
        let mut out = vec![0.0f64];
        out[0] = if p == 0 {
            1.0
        } else {
            1.0 / (1.0 - phi[0] * phi[0])
        };
        return out;
    }
    if p > 0 {
        let mut rbar = vec![0.0f64; nrbar];
        let mut thetab = vec![0.0f64; np];
        let mut xnext = vec![0.0f64; np];
        let mut xrow = vec![0.0f64; np];
        let mut ind = 0usize;
        let mut ind1: i64 = -1;
        let npr = np - r;
        let npr1 = npr + 1;
        let mut indj = npr;
        let mut ind2 = npr as i64 - 1;
        for j in 0..r {
            let phij = if j < p { phi[j] } else { 0.0 };
            xnext[indj] = 0.0;
            indj += 1;
            let mut indi = npr1 + j;
            for i in j..r {
                let mut ynext = v[ind];
                ind += 1;
                let phii = if i < p { phi[i] } else { 0.0 };
                if j != r - 1 {
                    xnext[indj] = -phii;
                    if i != r - 1 {
                        xnext[indi] -= phij;
                        ind1 += 1;
                        xnext[ind1 as usize] = -1.0;
                    }
                }
                xnext[npr] = -phii * phij;
                ind2 += 1;
                if ind2 >= np as i64 {
                    ind2 = 0;
                }
                xnext[ind2 as usize] += 1.0;
                inclu2(
                    np,
                    &xnext.clone(),
                    &mut xrow,
                    &mut ynext,
                    &mut p_vec,
                    &mut rbar,
                    &mut thetab,
                );
                xnext[ind2 as usize] = 0.0;
                if i != r - 1 {
                    xnext[indi] = 0.0;
                    indi += 1;
                    xnext[ind1 as usize] = 0.0;
                }
            }
        }
        // Backsubstitution exactly as the reversed lattice arranges.
        let mut ithisr = nrbar as i64 - 1;
        let mut im = np as i64 - 1;
        for i in 0..np {
            let mut bi = thetab[im as usize];
            let mut jm = np as i64 - 1;
            for _j in 0..i {
                bi = (-rbar[ithisr as usize]).mul_add(p_vec[jm as usize], bi);
                ithisr -= 1;
                jm -= 1;
            }
            p_vec[im as usize] = bi;
            im -= 1;
        }
        // Reordering exactly as GNU's arrangement.
        xnext[..r].copy_from_slice(&p_vec[npr..(r + npr)]);
        let mut ind = np as i64 - 1;
        let mut ind1b = npr as i64 - 1;
        for _i in 0..npr {
            p_vec[ind as usize] = p_vec[ind1b as usize];
            ind -= 1;
            ind1b -= 1;
        }
        p_vec[..r].copy_from_slice(&xnext[..r]);
    } else {
        // the pure-MA lattice exactly as the cumulative arrangement
        let mut indn = np as i64;
        let mut ind = np as i64;
        for i in 0..r {
            for j in 0..=i {
                ind -= 1;
                p_vec[ind as usize] = v[ind as usize];
                if j != 0 {
                    indn -= 1;
                    let add = p_vec[indn as usize];
                    p_vec[ind as usize] += add;
                }
            }
        }
    }
    // Expansion into the full symmetric matrix exactly as GNU arranges —
    // the unpacking operates on the SAME memory as the packed vec, so
    // positions the loop never writes retain their packed values, which
    // are already the correct matrix entries by construction.
    let mut out = vec![0.0f64; r * r];
    out[..np].copy_from_slice(&p_vec[..np]);
    let mut ind = np as i64;
    for i in (1..r).rev() {
        for j in (i..r).rev() {
            ind -= 1;
            let val = out[ind as usize];
            out[r * i + j] = val;
        }
    }
    for i in 0..r.saturating_sub(1) {
        for j in (i + 1)..r {
            out[i + r * j] = out[j + r * i];
        }
    }
    // GNU's storage is column-major exactly as R's matrices — the C writes
    // P[r*i + j] with the transposed reading, so the flattened output here
    // matches GNU's column-major layout directly.
    out
}

/// GNU's partrans exactly — the tanh partial-autocorrelation transform
/// followed by the Durbin-Levinson recursion.
pub fn partrans(p: usize, raw: &[f64]) -> Vec<f64> {
    assert!(p <= 100, "can only transform 100 pars in arima0");
    let mut new = vec![0.0f64; p];
    let mut work = vec![0.0f64; p];
    for j in 0..p {
        work[j] = r_system_math::host_tanh(raw[j]);
        new[j] = work[j];
    }
    for j in 1..p {
        let a = new[j];
        for k in 0..j {
            work[k] = (-a).mul_add(new[j - k - 1], work[k]);
        }
        new[..j].copy_from_slice(&work[..j]);
    }
    new
}

/// GNU's invpartrans exactly — the inverse Durbin-Levinson recursion and
/// final atanh mapping back to the unconstrained scale.
pub fn invpartrans(p: usize, phi: &[f64]) -> Vec<f64> {
    assert!(p <= 100, "can only transform 100 pars in arima0");
    let mut new = phi[..p].to_vec();
    let mut work = new.clone();
    for j in (1..p).rev() {
        let a = new[j];
        for k in 0..j {
            let numerator = a.mul_add(new[j - k - 1], new[k]);
            let denominator = (-a).mul_add(a, 1.0);
            work[k] = numerator / denominator;
        }
        new[..j].copy_from_slice(&work[..j]);
    }
    for value in &mut new {
        *value = r_system_math::host_atanh(*value);
    }
    new
}

/// GNU's ARIMA_undoPars exactly — forward transformation of the ordinary
/// and seasonal AR blocks, all other coefficients passed through.
pub fn arima_undo_pars(input: &[f64], arma: &[i32]) -> Vec<f64> {
    let mut out = input.to_vec();
    let mp = arma[0] as usize;
    let mq = arma[1] as usize;
    let msp = arma[2] as usize;
    if mp > 0 {
        out[..mp].copy_from_slice(&partrans(mp, input));
    }
    let v = mp + mq;
    if msp > 0 {
        let transformed = partrans(msp, &input[v..]);
        out[v..v + msp].copy_from_slice(&transformed);
    }
    out
}

/// GNU's ARIMA_Invtrans exactly — inverse transformation of the ordinary
/// and seasonal AR blocks.
pub fn arima_invtrans(input: &[f64], arma: &[i32]) -> Vec<f64> {
    let mut out = input.to_vec();
    let mp = arma[0] as usize;
    let mq = arma[1] as usize;
    let msp = arma[2] as usize;
    if mp > 0 {
        out[..mp].copy_from_slice(&invpartrans(mp, input));
    }
    let v = mp + mq;
    if msp > 0 {
        let transformed = invpartrans(msp, &input[v..]);
        out[v..v + msp].copy_from_slice(&transformed);
    }
    out
}

/// GNU's ARIMA_transPars exactly — optional forward AR transformation and
/// seasonal multiplicative expansion into the phi/theta coefficient lattice.
pub fn arima_trans_pars(input: &[f64], arma: &[i32], trans: bool) -> (Vec<f64>, Vec<f64>) {
    let mp = arma[0] as usize;
    let mq = arma[1] as usize;
    let msp = arma[2] as usize;
    let msq = arma[3] as usize;
    let ns = arma[4] as usize;
    let p = mp + ns * msp;
    let q = mq + ns * msq;
    let params = if trans {
        arima_undo_pars(input, arma)
    } else {
        input.to_vec()
    };
    let mut phi = vec![0.0f64; p];
    let mut theta = vec![0.0f64; q];
    phi[..mp].copy_from_slice(&params[..mp]);
    theta[..mq].copy_from_slice(&params[mp..mp + mq]);
    if ns > 0 {
        for j in 0..msp {
            phi[(j + 1) * ns - 1] += params[j + mp + mq];
            for i in 0..mp {
                phi[(j + 1) * ns + i] =
                    (-params[i]).mul_add(params[j + mp + mq], phi[(j + 1) * ns + i]);
            }
        }
        for j in 0..msq {
            theta[(j + 1) * ns - 1] += params[j + mp + mq + msp];
            for i in 0..mq {
                theta[(j + 1) * ns + i] =
                    params[i + mp].mul_add(params[j + mp + mq + msp], theta[(j + 1) * ns + i]);
            }
        }
    }
    (phi, theta)
}

/// GNU's finite-difference ARIMA_Gradtrans exactly, including the fixed
/// 1e-3 perturbation and the n×n identity outside the transformed blocks.
pub fn arima_gradtrans(input: &[f64], arma: &[i32]) -> Vec<f64> {
    const EPS: f64 = 1e-3;
    let mp = arma[0] as usize;
    let mq = arma[1] as usize;
    let msp = arma[2] as usize;
    let n = input.len();
    let mut out = vec![0.0f64; n * n];
    for i in 0..n {
        out[i + i * n] = 1.0;
    }
    if mp > 0 {
        let mut w1 = input[..mp].to_vec();
        let w2 = partrans(mp, &w1);
        for i in 0..mp {
            w1[i] += EPS;
            let w3 = partrans(mp, &w1);
            for j in 0..mp {
                out[i + j * n] = (w3[j] - w2[j]) / EPS;
            }
            w1[i] -= EPS;
        }
    }
    if msp > 0 {
        let v = mp + mq;
        let mut w1 = input[v..v + msp].to_vec();
        let w2 = partrans(msp, &w1);
        for i in 0..msp {
            w1[i] += EPS;
            let w3 = partrans(msp, &w1);
            for j in 0..msp {
                out[i + v + (j + v) * n] = (w3[j] - w2[j]) / EPS;
            }
            w1[i] -= EPS;
        }
    }
    out
}

/// GNU's ARIMA_CSS exactly — ordinary then seasonal differencing followed
/// by the conditional sum-of-squares recursion. Returns (ssq/nu, resid).
pub fn arima_css(
    y: &[f64],
    arma: &[i32],
    phi: &[f64],
    theta: &[f64],
    ncond: usize,
) -> (f64, Vec<f64>) {
    let n = y.len();
    let p = phi.len();
    let q = theta.len();
    let mut w = y.to_vec();
    for _ in 0..arma[5] {
        for l in (1..n).rev() {
            w[l] -= w[l - 1];
        }
    }
    let ns = arma[4] as usize;
    for _ in 0..arma[6] {
        for l in (ns..n).rev() {
            w[l] -= w[l - ns];
        }
    }
    let mut resid = vec![0.0f64; n];
    let mut ssq = 0.0;
    let mut nu = 0.0;
    for l in ncond..n {
        let mut tmp = w[l];
        for j in 0..p.min(l) {
            tmp = (-phi[j]).mul_add(w[l - j - 1], tmp);
        }
        let upper = (l - ncond).min(q);
        for j in 0..upper {
            tmp = (-theta[j]).mul_add(resid[l - j - 1], tmp);
        }
        resid[l] = tmp;
        if !tmp.is_nan() {
            nu += 1.0;
            ssq = crate::blas_madd(tmp, tmp, ssq);
        }
    }
    (ssq / nu, resid)
}

/// Dense linear solve in the same LAPACK dgesv operation order used by
/// rport's solve primitive: partial-pivot LU followed by unit-forward and
/// backward triangular substitution. The input matrix is column-major.
fn solve_linear_system(matrix: &[f64], rhs: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut lu = matrix.to_vec();
    let mut x = rhs.to_vec();
    let mut pivots = vec![0usize; n];
    for j in 0..n {
        let mut piv = j;
        let mut best = lu[j * n + j].abs();
        for i in (j + 1)..n {
            let mag = lu[j * n + i].abs();
            if mag > best {
                best = mag;
                piv = i;
            }
        }
        pivots[j] = piv;
        if lu[j * n + piv] == 0.0 {
            return None;
        }
        if piv != j {
            for col in 0..n {
                lu.swap(col * n + j, col * n + piv);
            }
        }
        if j + 1 < n {
            let inv = 1.0 / lu[j * n + j];
            for i in (j + 1)..n {
                lu[j * n + i] *= inv;
            }
            for col in (j + 1)..n {
                for i in (j + 1)..n {
                    lu[col * n + i] =
                        crate::blas_madd(-lu[j * n + i], lu[col * n + j], lu[col * n + i]);
                }
            }
        }
    }
    for (j, &pivot) in pivots.iter().enumerate() {
        if pivot != j {
            x.swap(j, pivot);
        }
    }
    for j in 0..n {
        if x[j] != 0.0 {
            for i in (j + 1)..n {
                x[i] = crate::blas_madd(-lu[j * n + i], x[j], x[i]);
            }
        }
    }
    for j in (0..n).rev() {
        x[j] /= lu[j * n + j];
        if j > 0 && x[j] != 0.0 {
            for i in 0..j {
                x[i] = crate::blas_madd(-lu[j * n + i], x[j], x[i]);
            }
        }
    }
    Some(x)
}

/// GNU's Rossignol getQ0bis exactly — the alternative stationary ARMA
/// covariance construction expressed through the AR autocovariance solve
/// and the cross-correlation forward recursion. The returned matrix is
/// column-major and explicitly symmetrized exactly as the C routine does.
pub fn getq0bis(phi: &[f64], theta: &[f64]) -> Option<Vec<f64>> {
    let p = phi.len();
    let q = theta.len();
    let r = p.max(q + 1);
    let mut out = vec![0.0f64; r * r];
    let mut ttheta = vec![0.0f64; q + 1];
    ttheta[0] = 1.0;
    ttheta[1..q + 1].copy_from_slice(&theta[..q]);
    if p > 0 {
        let r2 = (p + q).max(p + 1);
        let mut gam = vec![0.0f64; r2 * r2];
        let mut tphi = vec![0.0f64; p + 1];
        tphi[0] = 1.0;
        for i in 1..p + 1 {
            tphi[i] = -phi[i - 1];
        }
        // C1[E]
        for j in 0..r2 {
            let mut i = j;
            while i < r2 && i - j < p + 1 {
                gam[j * r2 + i] += tphi[i - j];
                i += 1;
            }
        }
        // C2[E]
        for i in 0..r2 {
            let mut j = 1;
            while j < r2 && i + j < p + 1 {
                gam[j * r2 + i] += tphi[i + j];
                j += 1;
            }
        }
        let mut g = vec![0.0f64; r2];
        g[0] = 1.0;
        let u = solve_linear_system(&gam, &g, r2)?;
        // Q0 += A1 A SU A^T A1^T. Loop nesting and arithmetic order follow
        // the GNU C exactly; the final multiply-plus is contracted as the
        // GNU build does on this host.
        for i in 0..r {
            for j in i..r {
                let mut k = 0usize;
                while i + k < p {
                    let mut l = k;
                    while l - k < q + 1 {
                        let mut m = 0usize;
                        while j + m < p {
                            let mut n = m;
                            while n - m < q + 1 {
                                let product =
                                    phi[i + k] * phi[j + m] * ttheta[l - k] * ttheta[n - m];
                                out[r * i + j] = product.mul_add(u[l.abs_diff(n)], out[r * i + j]);
                                n += 1;
                            }
                            m += 1;
                        }
                        l += 1;
                    }
                    k += 1;
                }
            }
        }
        // rrz through the forward substitution recursion.
        let mut rrz = vec![0.0f64; q];
        for i in 0..q {
            rrz[i] = ttheta[i];
            let start = i.saturating_sub(p);
            for j in start..i {
                rrz[i] = (-rrz[j]).mul_add(tphi[i - j], rrz[i]);
            }
        }
        // Q0 += A1 SXZ A2^T + transpose.
        for i in 0..r {
            for j in i..r {
                let mut k = 0usize;
                while i + k < p {
                    let mut l = k + 1;
                    while j + l < q + 1 {
                        let product = phi[i + k] * ttheta[j + l];
                        out[r * i + j] = product.mul_add(rrz[l - k - 1], out[r * i + j]);
                        l += 1;
                    }
                    k += 1;
                }
                let mut k = 0usize;
                while j + k < p {
                    let mut l = k + 1;
                    while i + l < q + 1 {
                        let product = phi[j + k] * ttheta[i + l];
                        out[r * i + j] = product.mul_add(rrz[l - k - 1], out[r * i + j]);
                        l += 1;
                    }
                    k += 1;
                }
            }
        }
    }
    // Q0 += A2 A2^T.
    for i in 0..r {
        for j in i..r {
            let mut k = 0usize;
            while j + k < q + 1 {
                out[r * i + j] = ttheta[i + k].mul_add(ttheta[j + k], out[r * i + j]);
                k += 1;
            }
        }
    }
    for i in 0..r {
        for j in i + 1..r {
            out[r * j + i] = out[r * i + j];
        }
    }
    Some(out)
}

/// GNU's TSconv exactly — polynomial convolution in coefficient order.
pub fn tsconv(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0f64; a.len() + b.len() - 1];
    for (i, av) in a.iter().enumerate() {
        for (j, bv) in b.iter().enumerate() {
            out[i + j] = av.mul_add(*bv, out[i + j]);
        }
    }
    out
}

/// The arima_like result lattice — (ssq, sumlog, nu-based) scalars and the
/// residual/state vector outputs exactly as GNU's arima_like returns them.
pub type ArimaLikeResult = (f64, f64, f64, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>);

/// GNU's ARIMA_Like exactly — the specialized recursion exploiting the
/// ARMA state-space structure, returning (ssq, sumlog, nu) undivided
/// exactly as the C arranges. The covariance memory layout aliases
/// column-major r×r or rd×rd matrices exactly as GNU's arrays.
pub fn arima_like(
    y: &[f64],
    phi: &[f64],
    theta: &[f64],
    delta: &[f64],
    a0: &[f64],
    p_init: &[f64],
    pn_init: &[f64],
    up: i64,
) -> ArimaLikeResult {
    let n = y.len();
    let rd = a0.len();
    let p = phi.len();
    let q = theta.len();
    let d = delta.len();
    let r = rd - d;
    let mut a = a0.to_vec();
    let mut pcov = p_init.to_vec();
    // Pnew aliases Pn exactly as the C pointer arrangement — the diffuse
    // covariance constant through the early lattice until the recursion
    // writes into the same memory.
    let mut pnew = pn_init.to_vec();
    let mut anew = vec![0.0f64; rd];
    let mut m_vec = vec![0.0f64; rd];
    let mut mm = vec![0.0f64; rd * rd];
    let mut sumlog = 0.0;
    let mut ssq = 0.0;
    let mut nu = 0.0;
    let mut resid_out = vec![f64::from_bits(NA_REAL_BITS); n];
    for l in 0..n {
        // state prediction exactly as the specialized transition arranges
        for i in 0..r {
            let mut tmp = if i < r - 1 { a[i + 1] } else { 0.0 };
            if i < p {
                tmp = phi[i].mul_add(a[0], tmp);
            }
            anew[i] = tmp;
        }
        if d > 0 {
            anew[(r + 1)..rd].copy_from_slice(&a[(r + 1 - 1)..(rd - 1)]);
            let mut tmp = a[0];
            for i in 0..d {
                tmp = delta[i].mul_add(a[r + i], tmp);
            }
            anew[r] = tmp;
        }
        if l as i64 > up {
            if d == 0 {
                for i in 0..r {
                    let vi = if i == 0 {
                        1.0
                    } else if i - 1 < q {
                        theta[i - 1]
                    } else {
                        0.0
                    };
                    for j in 0..r {
                        let mut tmp = 0.0;
                        if j == 0 {
                            tmp = vi;
                        } else if j - 1 < q {
                            tmp = vi * theta[j - 1];
                        }
                        if i < p && j < p {
                            tmp = (phi[i] * phi[j]).mul_add(pcov[0], tmp);
                        }
                        if i < r - 1 && j < r - 1 {
                            tmp += pcov[i + 1 + r * (j + 1)];
                        }
                        if i < p && j < r - 1 {
                            tmp = phi[i].mul_add(pcov[j + 1], tmp);
                        }
                        if j < p && i < r - 1 {
                            tmp = phi[j].mul_add(pcov[i + 1], tmp);
                        }
                        pnew[i + r * j] = tmp;
                    }
                }
            } else {
                for i in 0..r {
                    for j in 0..rd {
                        let mut tmp = 0.0;
                        if i < p {
                            tmp = phi[i].mul_add(pcov[rd * j], tmp);
                        }
                        if i < r - 1 {
                            tmp += pcov[i + 1 + rd * j];
                        }
                        mm[i + rd * j] = tmp;
                    }
                }
                for j in 0..rd {
                    let mut tmp = pcov[rd * j];
                    for k in 0..d {
                        tmp = delta[k].mul_add(pcov[r + k + rd * j], tmp);
                    }
                    mm[r + rd * j] = tmp;
                }
                for i in 1..d {
                    for j in 0..rd {
                        mm[r + i + rd * j] = pcov[r + i - 1 + rd * j];
                    }
                }
                for i in 0..r {
                    for j in 0..rd {
                        let mut tmp = 0.0;
                        if i < p {
                            tmp = phi[i].mul_add(mm[j], tmp);
                        }
                        if i < r - 1 {
                            tmp += mm[rd * (i + 1) + j];
                        }
                        pnew[j + rd * i] = tmp;
                    }
                }
                for j in 0..rd {
                    let mut tmp = mm[j];
                    for k in 0..d {
                        tmp = delta[k].mul_add(mm[rd * (r + k) + j], tmp);
                    }
                    pnew[rd * r + j] = tmp;
                }
                for i in 1..d {
                    for j in 0..rd {
                        pnew[rd * (r + i) + j] = mm[rd * (r + i - 1) + j];
                    }
                }
                for i in 0..=q {
                    let vi = if i == 0 { 1.0 } else { theta[i - 1] };
                    for j in 0..=q {
                        let wj = if j == 0 { 1.0 } else { theta[j - 1] };
                        pnew[i + rd * j] = vi.mul_add(wj, pnew[i + rd * j]);
                    }
                }
            }
        }
        if !y[l].is_nan() {
            let mut resid = y[l] - anew[0];
            for i in 0..d {
                resid = (-delta[i]).mul_add(anew[r + i], resid);
            }
            for i in 0..rd {
                let mut tmp = pnew[i];
                for j in 0..d {
                    tmp = pnew[i + (r + j) * rd].mul_add(delta[j], tmp);
                }
                m_vec[i] = tmp;
            }
            let mut gain = m_vec[0];
            for j in 0..d {
                gain = delta[j].mul_add(m_vec[r + j], gain);
            }
            if gain < 1e4 {
                nu += 1.0;
                ssq += resid * resid / gain;
                sumlog += gain.ln();
            }
            resid_out[l] = resid / gain.sqrt();
            for i in 0..rd {
                a[i] = anew[i] + m_vec[i] * resid / gain;
            }
            for i in 0..rd {
                for j in 0..rd {
                    pcov[i + j * rd] = pnew[i + j * rd] - m_vec[i] * m_vec[j] / gain;
                }
            }
        } else {
            a[..rd].copy_from_slice(&anew[..rd]);
            pcov[..(rd * rd)].copy_from_slice(&pnew[..(rd * rd)]);
        }
    }
    // GNU's in-place mutation lattice exactly — the C arranges the final
    // filtered state, covariance and diffuse covariance back into the
    // model object; the pure lattice returns them for the caller to stamp.
    (ssq, sumlog, nu, resid_out, a, pcov, pnew)
}

/// GNU's generic Kalman filter result lattice: divided likelihood pair,
/// residual/state outputs, and the final mutable a/P/Pn model payload.
pub type KalmanLikeResult = (f64, f64, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>);

/// GNU's generic KalmanLike/KalmanRun exactly — the matrix-recursion
/// filter transliterated statement-for-statement. All matrices are
/// column-major flattened exactly as R arranges. Returns
/// (ssq/nu, sumlog/nu, resid, states) with states row-per-observation
/// flattened exactly as the C's n×p column-major matrix arranges.
pub fn kalman_like(
    y: &[f64],
    z: &[f64],
    a0: &[f64],
    p_init: &[f64],
    t_mat: &[f64],
    v_mat: &[f64],
    h: f64,
    pn_init: &[f64],
    up: i64,
) -> KalmanLikeResult {
    let n = y.len();
    let p = a0.len();
    let mut a = a0.to_vec();
    let mut pcov = p_init.to_vec();
    let mut pnew = pn_init.to_vec();
    let mut anew = vec![0.0f64; p];
    let mut m_vec = vec![0.0f64; p];
    let mut mm = vec![0.0f64; p * p];
    let mut sumlog = 0.0;
    let mut ssq = 0.0;
    let mut nu = 0.0f64;
    let mut resid_out = vec![f64::from_bits(NA_REAL_BITS); n];
    let mut states = vec![0.0f64; n * p];
    for l in 0..n {
        for i in 0..p {
            let mut tmp = 0.0;
            for k in 0..p {
                tmp = t_mat[i + p * k].mul_add(a[k], tmp);
            }
            anew[i] = tmp;
        }
        if l as i64 > up {
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = 0.0;
                    for k in 0..p {
                        tmp = t_mat[i + p * k].mul_add(pcov[k + p * j], tmp);
                    }
                    mm[i + p * j] = tmp;
                }
            }
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = v_mat[i + p * j];
                    for k in 0..p {
                        tmp = mm[i + p * k].mul_add(t_mat[j + p * k], tmp);
                    }
                    pnew[i + p * j] = tmp;
                }
            }
        }
        if !y[l].is_nan() {
            nu += 1.0;
            let mut resid0 = y[l];
            for i in 0..p {
                resid0 = (-z[i]).mul_add(anew[i], resid0);
            }
            let mut gain = h;
            for i in 0..p {
                let mut tmp = 0.0;
                for j in 0..p {
                    tmp = pnew[i + j * p].mul_add(z[j], tmp);
                }
                m_vec[i] = tmp;
                gain = z[i].mul_add(tmp, gain);
            }
            ssq += resid0 * resid0 / gain;
            resid_out[l] = resid0 / gain.sqrt();
            sumlog += gain.ln();
            for i in 0..p {
                a[i] = anew[i] + m_vec[i] * resid0 / gain;
            }
            for i in 0..p {
                for j in 0..p {
                    pcov[i + j * p] = pnew[i + j * p] - m_vec[i] * m_vec[j] / gain;
                }
            }
        } else {
            a[..p].copy_from_slice(&anew[..p]);
            pcov[..(p * p)].copy_from_slice(&pnew[..(p * p)]);
        }
        for j in 0..p {
            states[l + n * j] = a[j];
        }
    }
    (ssq / nu, sumlog / nu, resid_out, states, a, pcov, pnew)
}

/// GNU's KalmanFore exactly — the forward prediction recursion.
pub fn kalman_fore(
    n_ahead: usize,
    z: &[f64],
    a0: &[f64],
    p_init: &[f64],
    t_mat: &[f64],
    v_mat: &[f64],
    h: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let p = a0.len();
    let mut a = a0.to_vec();
    let mut pcov = p_init.to_vec();
    let mut anew = vec![0.0f64; p];
    let mut pnew = vec![0.0f64; p * p];
    let mut mm = vec![0.0f64; p * p];
    let mut forecasts = vec![0.0f64; n_ahead];
    let mut se = vec![0.0f64; n_ahead];
    for l in 0..n_ahead {
        let mut fc = 0.0;
        for i in 0..p {
            let mut tmp = 0.0;
            for k in 0..p {
                tmp = t_mat[i + p * k].mul_add(a[k], tmp);
            }
            anew[i] = tmp;
            fc = tmp.mul_add(z[i], fc);
        }
        a[..p].copy_from_slice(&anew[..p]);
        forecasts[l] = fc;
        for i in 0..p {
            for j in 0..p {
                let mut tmp = 0.0;
                for k in 0..p {
                    tmp = t_mat[i + p * k].mul_add(pcov[k + p * j], tmp);
                }
                mm[i + p * j] = tmp;
            }
        }
        for i in 0..p {
            for j in 0..p {
                let mut tmp = v_mat[i + p * j];
                for k in 0..p {
                    tmp = mm[i + p * k].mul_add(t_mat[j + p * k], tmp);
                }
                pnew[i + p * j] = tmp;
            }
        }
        let mut tmp = h;
        for i in 0..p {
            for j in 0..p {
                tmp = (z[i] * z[j]).mul_add(pnew[i + p * j], tmp);
            }
        }
        se[l] = tmp;
        pcov[..(p * p)].copy_from_slice(&pnew[..(p * p)]);
    }
    (forecasts, se, a, pcov)
}

/// GNU's KalmanSmooth exactly — the forward filter storing the gain/M/Pt
/// lattice, then the backward rt/Nt recursion and the final variance
/// arrangement, transliterated statement-for-statement. Returns
/// (smooth_flat, var_flat) both in the column-major layout the C writes.
pub fn kalman_smooth(
    y: &[f64],
    z: &[f64],
    a0: &[f64],
    p_init: &[f64],
    t_mat: &[f64],
    v_mat: &[f64],
    h: f64,
    pn_init: &[f64],
    up: i64,
) -> (Vec<f64>, Vec<f64>) {
    let n = y.len();
    let p = a0.len();
    let mut a = a0.to_vec();
    let mut pcov = p_init.to_vec();
    let mut pnew = pn_init.to_vec();
    let mut anew = vec![0.0f64; p];
    let mut m_vec = vec![0.0f64; p];
    let mut mm = vec![0.0f64; p * p];
    let mut l_mat = vec![0.0f64; p * p];
    let mut at = vec![0.0f64; n * p];
    let mut pt = vec![0.0f64; n * p * p];
    let mut gains = vec![f64::NAN; n];
    let mut resids = vec![f64::NAN; n];
    let mut mt = vec![0.0f64; n * p];
    for l in 0..n {
        for i in 0..p {
            let mut tmp = 0.0;
            for k in 0..p {
                tmp = t_mat[i + p * k].mul_add(a[k], tmp);
            }
            anew[i] = tmp;
        }
        if l as i64 > up {
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = 0.0;
                    for k in 0..p {
                        tmp = t_mat[i + p * k].mul_add(pcov[k + p * j], tmp);
                    }
                    mm[i + p * j] = tmp;
                }
            }
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = v_mat[i + p * j];
                    for k in 0..p {
                        tmp = mm[i + p * k].mul_add(t_mat[j + p * k], tmp);
                    }
                    pnew[i + p * j] = tmp;
                }
            }
        }
        for i in 0..p {
            at[l + n * i] = anew[i];
        }
        for i in 0..p * p {
            pt[l + n * i] = pnew[i];
        }
        if !y[l].is_nan() {
            let mut resid0 = y[l];
            for i in 0..p {
                resid0 = (-z[i]).mul_add(anew[i], resid0);
            }
            let mut gain = h;
            for i in 0..p {
                let mut tmp = 0.0;
                for j in 0..p {
                    tmp = pnew[i + j * p].mul_add(z[j], tmp);
                }
                mt[l + n * i] = tmp;
                m_vec[i] = tmp;
                gain = z[i].mul_add(tmp, gain);
            }
            gains[l] = gain;
            resids[l] = resid0;
            for i in 0..p {
                a[i] = anew[i] + m_vec[i] * resid0 / gain;
            }
            for i in 0..p {
                for j in 0..p {
                    pcov[i + j * p] = pnew[i + j * p] - m_vec[i] * m_vec[j] / gain;
                }
            }
        } else {
            for i in 0..p {
                a[i] = anew[i];
                mt[l + n * i] = 0.0;
            }
            pcov[..(p * p)].copy_from_slice(&pnew[..(p * p)]);
        }
    }
    // the backward pass exactly as the rt/Nt recursion arranges
    let mut rt = vec![0.0f64; n * p];
    let mut nt = vec![0.0f64; n * p * p];
    for l in (0..n).rev() {
        let gn;
        if !gains[l].is_nan() {
            gn = 1.0 / gains[l];
            for i in 0..p {
                rt[l + n * i] = z[i] * resids[l] * gn;
            }
        } else {
            for i in 0..p {
                rt[l + n * i] = 0.0;
            }
            gn = 0.0;
        }
        for i in 0..p {
            for j in 0..p {
                nt[l + n * i + n * p * j] = z[i] * z[j] * gn;
            }
        }
        if l < n - 1 {
            for i in 0..p {
                for j in 0..p {
                    let base = if i == j { 1.0 } else { 0.0 };
                    mm[i + p * j] = (-(mt[l + n * i] * z[j])).mul_add(gn, base);
                }
            }
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = 0.0;
                    for k in 0..p {
                        tmp = t_mat[i + p * k].mul_add(mm[k + p * j], tmp);
                    }
                    l_mat[i + p * j] = tmp;
                }
            }
            for i in 0..p {
                let mut tmp = 0.0;
                for j in 0..p {
                    tmp = l_mat[j + p * i].mul_add(rt[l + 1 + n * j], tmp);
                }
                rt[l + n * i] += tmp;
            }
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = 0.0;
                    for k in 0..p {
                        tmp = l_mat[k + p * i].mul_add(nt[l + 1 + n * k + n * p * j], tmp);
                    }
                    mm[i + p * j] = tmp;
                }
            }
            for i in 0..p {
                for j in 0..p {
                    let mut tmp = 0.0;
                    for k in 0..p {
                        tmp = mm[i + p * k].mul_add(l_mat[k + p * j], tmp);
                    }
                    nt[l + n * i + n * p * j] += tmp;
                }
            }
        }
        for i in 0..p {
            let mut tmp = 0.0;
            for j in 0..p {
                tmp = pt[l + n * i + n * p * j].mul_add(rt[l + n * j], tmp);
            }
            at[l + n * i] += tmp;
        }
    }
    // the final variance arrangement exactly as the C arranges
    for l in 0..n {
        for i in 0..p {
            for j in 0..p {
                let mut tmp = 0.0;
                for k in 0..p {
                    tmp = pt[l + n * i + n * p * k].mul_add(nt[l + n * k + n * p * j], tmp);
                }
                mm[i + p * j] = tmp;
            }
        }
        for i in 0..p {
            for j in 0..p {
                let mut tmp = pt[l + n * i + n * p * j];
                for k in 0..p {
                    tmp = (-mm[i + p * k]).mul_add(pt[l + n * k + n * p * j], tmp);
                }
                nt[l + n * i + n * p * j] = tmp;
            }
        }
    }
    (at, nt)
}
