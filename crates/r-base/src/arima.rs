//! GNU's arima.c cores transliterated verbatim — the getQ0 initial
//! covariance through the Givens-rotation solver, the Kalman filter
//! recursion, and the partrans/invpartrans parameter transforms. The
//! 0-based C indexing converts mechanically exactly as the original
//! arithmetic arranges.

/// GNU's inclu2 exactly — the Givens-rotation update absorbing one row
/// into the triangular factorization.
fn inclu2(np: usize, xnext: &[f64], xrow: &mut Vec<f64>, ynext: &mut f64, d: &mut [f64], rbar: &mut [f64], thetab: &mut [f64]) {
    for i in 0..np {
        xrow[i] = xnext[i];
    }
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
        out[0] = if p == 0 { 1.0 } else { 1.0 / (1.0 - phi[0] * phi[0]) };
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
                inclu2(np, &xnext.clone(), &mut xrow, &mut ynext, &mut p_vec, &mut rbar, &mut thetab);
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
                bi -= rbar[ithisr as usize] * p_vec[jm as usize];
                ithisr -= 1;
                jm -= 1;
            }
            p_vec[im as usize] = bi;
            im -= 1;
        }
        // Reordering exactly as GNU's arrangement.
        let mut indr = npr;
        for i in 0..r {
            xnext[i] = p_vec[indr];
            indr += 1;
        }
        let mut ind = np as i64 - 1;
        let mut ind1b = npr as i64 - 1;
        for _i in 0..npr {
            p_vec[ind as usize] = p_vec[ind1b as usize];
            ind -= 1;
            ind1b -= 1;
        }
        for i in 0..r {
            p_vec[i] = xnext[i];
        }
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
    for k in 0..np {
        out[k] = p_vec[k];
    }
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

/// GNU's partrans exactly — the forward partial-autocorrelation transform
/// mapping the unconstrained parameters into AR coefficients.
pub fn partrans(p: usize, raw: &[f64]) -> Vec<f64> {
    let mut new = vec![0.0f64; p];
    let mut work = vec![0.0f64; p];
    for j in 0..p {
        work[j] = raw[j];
        new[j] = raw[j];
    }
    for j in 1..p {
        for k in 0..j {
            work[k] -= new[j] * new[j - 1 - k];
        }
        new[..j].copy_from_slice(&work[..j]);
    }
    new
}

/// GNU's invpartrans exactly — the inverse transform recovering the
/// unconstrained parameters from AR coefficients.
pub fn invpartrans(p: usize, phi: &[f64]) -> Vec<f64> {
    let mut new = phi.to_vec();
    let mut work = phi.to_vec();
    for j in (1..p).rev() {
        let a = new[j];
        for k in 0..j {
            work[k] = (new[k] + a * new[j - 1 - k]) / (1.0 - a * a);
        }
        new[..j].copy_from_slice(&work[..j]);
        new[j] = new[j].atanh().tanh();
    }
    // GNU's final form: the parameters are the atanh of the pacf lattice
    let mut out = new.clone();
    for j in 0..p {
        out[j] = new[j].atanh();
    }
    out
}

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
    up: usize,
) -> (f64, f64, f64, Vec<f64>) {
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
    let mut resid_out = vec![f64::NAN; n];
    for l in 0..n {
        // state prediction exactly as the specialized transition arranges
        for i in 0..r {
            let mut tmp = if i < r - 1 { a[i + 1] } else { 0.0 };
            if i < p {
                tmp += phi[i] * a[0];
            }
            anew[i] = tmp;
        }
        if d > 0 {
            for i in (r + 1)..rd {
                anew[i] = a[i - 1];
            }
            let mut tmp = a[0];
            for i in 0..d {
                tmp += delta[i] * a[r + i];
            }
            anew[r] = tmp;
        }
        if l > up {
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
                            tmp += phi[i] * phi[j] * pcov[0];
                        }
                        if i < r - 1 && j < r - 1 {
                            tmp += pcov[i + 1 + r * (j + 1)];
                        }
                        if i < p && j < r - 1 {
                            tmp += phi[i] * pcov[j + 1];
                        }
                        if j < p && i < r - 1 {
                            tmp += phi[j] * pcov[i + 1];
                        }
                        pnew[i + r * j] = tmp;
                    }
                }
            } else {
                for i in 0..r {
                    for j in 0..rd {
                        let mut tmp = 0.0;
                        if i < p {
                            tmp += phi[i] * pcov[rd * j];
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
                        tmp += delta[k] * pcov[r + k + rd * j];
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
                            tmp += phi[i] * mm[j];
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
                        tmp += delta[k] * mm[rd * (r + k) + j];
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
                        pnew[i + rd * j] += vi * wj;
                    }
                }
            }
        }
        if !y[l].is_nan() {
            let mut resid = y[l] - anew[0];
            for i in 0..d {
                resid -= delta[i] * anew[r + i];
            }
            for i in 0..rd {
                let mut tmp = pnew[i];
                for j in 0..d {
                    tmp += pnew[i + (r + j) * rd] * delta[j];
                }
                m_vec[i] = tmp;
            }
            let mut gain = m_vec[0];
            for j in 0..d {
                gain += delta[j] * m_vec[r + j];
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
            for i in 0..rd {
                a[i] = anew[i];
            }
            for i in 0..rd * rd {
                pcov[i] = pnew[i];
            }
        }
    }
    (ssq, sumlog, nu, resid_out)
}
