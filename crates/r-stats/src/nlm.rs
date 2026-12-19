//! Safe port of the Dennis–Schnabel uncmin minimizer exactly as R's
//! optimize.c drives it — method 1 line search, secant or analytic
//! Hessian, finite differences mirroring the original arithmetic.

// Dennis-Schnabel uncmin port preserves reference signatures and indexed loops verbatim.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use r_core::eval::RSignal;

pub trait Objective {
    fn value(&mut self, x: &[f64]) -> Result<f64, RSignal>;
    fn gradient(&mut self, x: &[f64], dst: &mut [f64]) -> Result<(), RSignal>;
    fn hessian(&mut self, x: &[f64], dst: &mut [f64]) -> Result<(), RSignal>;
}

#[inline(always)]
fn sqrt(x: f64) -> f64 {
    x.sqrt()
}
#[inline(always)]
fn fabs(x: f64) -> f64 {
    x.abs()
}
#[inline(always)]
fn pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}
#[inline(always)]
fn fmax2(a: f64, b: f64) -> f64 {
    a.max(b)
}
#[inline(always)]
fn fmin2(a: f64, b: f64) -> f64 {
    a.min(b)
}

#[inline(always)]
fn ddot(n: usize, dx: &[f64], dy: &[f64]) -> f64 {
    let mut s = 0.0_f64;
    for i in 0..n {
        s = dx[i].mul_add(dy[i], s);
    }
    s
}

#[inline(always)]
fn dnrm2(n: usize, x: &[f64]) -> f64 {
    let mut sum = 0.0_f64;
    for i in 0..n {
        sum = x[i].mul_add(x[i], sum);
    }
    sqrt(sum)
}

fn dtrsl(a: &[f64], nr: usize, n: usize, x: &mut [f64], job: i32) {
    if job == 0 {
        for j in 0..n {
            if a[j * nr + j] == 0.0 {
                return;
            }
            x[j] /= a[j * nr + j];
            let tmp = x[j];
            for i in (j + 1)..n {
                x[i] = (-tmp).mul_add(a[j * nr + i], x[i]);
            }
        }
    } else {
        for j in (0..n).rev() {
            let mut tmp = x[j];
            for i in (j + 1)..n {
                tmp -= a[j * nr + i] * x[i];
            }
            if a[j * nr + j] == 0.0 {
                return;
            }
            x[j] = tmp / a[j * nr + j];
        }
    }
}

fn mvmltl(nr: usize, n: usize, a: &[f64], x: &[f64], y: &mut [f64]) {
    for i in 0..n {
        let mut sum = 0.0;
        for j in 0..=i {
            sum = a[i + j * nr].mul_add(x[j], sum);
        }
        y[i] = sum;
    }
}

fn mvmltu(nr: usize, n: usize, a: &[f64], x: &[f64], y: &mut [f64]) {
    for i in 0..n {
        y[i] = ddot(n - i, &a[i + i * nr..], &x[i..]);
    }
}

fn lltslv(nr: usize, n: usize, a: &[f64], x: &mut [f64], b: &[f64]) {
    x[..n].copy_from_slice(&b[..n]);
    dtrsl(a, nr, n, x, 0);
    dtrsl(a, nr, n, x, 10);
}

fn choldc(nr: usize, n: usize, a: &mut [f64], diagmx: f64, tol: f64, addmax: &mut f64) {
    *addmax = 0.0;
    let aminl = sqrt(diagmx * tol);
    let amnlsq = aminl * aminl;

    for i in 0..n {
        for j in 0..i {
            let mut sum = 0.0;
            for k in 0..j {
                sum += a[i + k * nr] * a[j + k * nr];
            }
            a[i + j * nr] = (a[i + j * nr] - sum) / a[j + j * nr];
        }
        let mut sum = 0.0;
        for k in 0..i {
            sum += a[i + k * nr] * a[i + k * nr];
        }
        let tmp1 = a[i + i * nr] - sum;
        if tmp1 >= amnlsq {
            a[i + i * nr] = sqrt(tmp1);
        } else {
            let mut offmax = 0.0;
            for j in 0..i {
                let tmp2 = fabs(a[i + j * nr]);
                if offmax < tmp2 {
                    offmax = tmp2;
                }
            }
            if offmax <= amnlsq {
                offmax = amnlsq;
            }
            a[i + i * nr] = sqrt(offmax);
            let tmp2 = offmax - tmp1;
            if *addmax < tmp2 {
                *addmax = tmp2;
            }
        }
    }
}

fn qraux1(nr: usize, n: usize, r: &mut [f64], i: usize) {
    let mut r1_idx = i + i * nr;
    let mut r2_idx = r1_idx + 1;
    let mut n_remaining = n - i;
    while n_remaining > 0 {
        r.swap(r1_idx, r2_idx);
        r1_idx += nr;
        r2_idx += nr;
        n_remaining -= 1;
    }
}

fn qraux2(nr: usize, n: usize, r: &mut [f64], i: usize, a: f64, b: f64) {
    let den = a.hypot(b);
    let c = a / den;
    let s = b / den;
    let mut r1_idx = i + i * nr;
    let mut r2_idx = r1_idx + 1;
    let mut n_remaining = n - i;
    while n_remaining > 0 {
        let y = r[r1_idx];
        let z = r[r2_idx];
        // Preserve the first product as the contracted term in each QR rotation.
        r[r1_idx] = crate::blas_madd(c, y, -(s * z));
        r[r2_idx] = crate::blas_madd(s, y, c * z);
        r1_idx += nr;
        r2_idx += nr;
        n_remaining -= 1;
    }
}

fn qrupdt(nr: usize, n: usize, a: &mut [f64], u: &mut [f64], v: &[f64]) {
    let mut k = n - 1;
    while k > 0 && u[k] == 0.0 {
        k -= 1;
    }
    if k > 0 {
        let mut ii = k;
        while ii > 0 {
            let i = ii - 1;
            if u[i] == 0.0 {
                qraux1(nr, n, a, i);
                u[i] = u[ii];
            } else {
                qraux2(nr, n, a, i, u[i], -u[ii]);
                u[i] = u[i].hypot(u[ii]);
            }
            ii = i;
        }
    }
    for j in 0..n {
        a[j * nr] = u[0].mul_add(v[j], a[j * nr]);
    }
    for i in 0..k {
        if a[i + i * nr] == 0.0 {
            qraux1(nr, n, a, i);
        } else {
            let t1 = a[i + i * nr];
            let t2 = -a[i + 1 + i * nr];
            qraux2(nr, n, a, i, t1, t2);
        }
    }
}

fn chlhsn(nr: usize, n: usize, a: &mut [f64], epsm: f64, sx: &[f64], udiag: &mut [f64]) {
    for j in 0..n {
        for i in j..n {
            a[i + j * nr] /= sx[i] * sx[j];
        }
    }
    let tol = sqrt(epsm);
    let mut diagmx = a[0];
    let mut diagmn = a[0];
    for i in 1..n {
        let tmp = a[i + i * nr];
        if diagmn > tmp {
            diagmn = tmp;
        }
        if diagmx < tmp {
            diagmx = tmp;
        }
    }
    let posmax = fmax2(diagmx, 0.0);
    if diagmn <= posmax * tol {
        let mut amu = tol * (posmax - diagmn) - diagmn;
        if amu == 0.0 {
            let mut offmax = 0.0;
            for i in 1..n {
                for j in 0..i {
                    let tmp = fabs(a[i + j * nr]);
                    if offmax < tmp {
                        offmax = tmp;
                    }
                }
            }
            if offmax == 0.0 {
                amu = 1.0;
            } else {
                amu = offmax * (tol + 1.0);
            }
        }
        for i in 0..n {
            a[i + i * nr] += amu;
        }
        diagmx += amu;
    }
    for i in 0..n {
        udiag[i] = a[i + i * nr];
        for j in 0..i {
            a[j + i * nr] = a[i + j * nr];
        }
    }
    let mut addmax = 0.0;
    choldc(nr, n, a, diagmx, tol, &mut addmax);
    if addmax > 0.0 {
        for i in 0..n {
            a[i + i * nr] = udiag[i];
            for j in 0..i {
                a[i + j * nr] = a[j + i * nr];
            }
        }
        let mut evmin = 0.0;
        let mut evmax = a[0];
        for i in 0..n {
            let mut offrow = 0.0;
            for j in 0..i {
                offrow += fabs(a[i + j * nr]);
            }
            for j in (i + 1)..n {
                offrow += fabs(a[j + i * nr]);
            }
            let tmp = a[i + i * nr] - offrow;
            if evmin > tmp {
                evmin = tmp;
            }
            let tmp = a[i + i * nr] + offrow;
            if evmax < tmp {
                evmax = tmp;
            }
        }
        let sdd = tol * (evmax - evmin) - evmin;
        let amu = fmin2(sdd, addmax);
        for i in 0..n {
            a[i + i * nr] += amu;
            udiag[i] = a[i + i * nr];
        }
        choldc(nr, n, a, 0.0, tol, &mut addmax);
    }
    for j in 0..n {
        for i in j..n {
            a[i + j * nr] *= sx[i];
        }
        for i in 0..j {
            a[i + j * nr] *= sx[i] * sx[j];
        }
        udiag[j] *= sx[j] * sx[j];
    }
}

fn hsnint(nr: usize, n: usize, a: &mut [f64], sx: &[f64], method: i32) {
    for i in 0..n {
        a[i + i * nr] = if method == 3 { sx[i] * sx[i] } else { sx[i] };
        for j in 0..i {
            a[i + j * nr] = 0.0;
        }
    }
}

// forward-difference gradient of f (m = 1 arrangement)
fn fstofd_f<O: Objective>(
    n: usize,
    xpls: &mut [f64],
    obj: &mut O,
    fpls: f64,
    g: &mut [f64],
    sx: &[f64],
    rnoise: f64,
) -> Result<(), RSignal> {
    for j in 0..n {
        let temp1 = fabs(xpls[j]);
        let temp2 = 1.0 / sx[j];
        let stepsz = sqrt(rnoise) * fmax2(temp1, temp2);
        let xtmpj = xpls[j];
        xpls[j] = xtmpj + stepsz;
        let fhat = obj.value(xpls)?;
        xpls[j] = xtmpj;
        g[j] = (fhat - fpls) / stepsz;
    }
    Ok(())
}

// forward-difference Hessian from the analytic gradient (m = n, icase 3)
fn fstofd_g<O: Objective>(
    nr: usize,
    n: usize,
    xpls: &mut [f64],
    obj: &mut O,
    gpls: &[f64],
    a: &mut [f64],
    sx: &[f64],
    rnoise: f64,
    fhat: &mut [f64],
) -> Result<(), RSignal> {
    for j in 0..n {
        let temp1 = fabs(xpls[j]);
        let temp2 = 1.0 / sx[j];
        let stepsz = sqrt(rnoise) * fmax2(temp1, temp2);
        let xtmpj = xpls[j];
        xpls[j] = xtmpj + stepsz;
        obj.gradient(xpls, fhat)?;
        xpls[j] = xtmpj;
        for i in 0..n {
            a[i + j * nr] = (fhat[i] - gpls[i]) / stepsz;
        }
    }
    if n > 1 {
        for i in 1..n {
            for j in 0..i {
                a[i + j * nr] = (a[i + j * nr] + a[j + i * nr]) / 2.0;
            }
        }
    }
    Ok(())
}

fn fstocd<O: Objective>(
    n: usize,
    x: &mut [f64],
    obj: &mut O,
    sx: &[f64],
    rnoise: f64,
    g: &mut [f64],
) -> Result<(), RSignal> {
    for i in 0..n {
        let xtempi = x[i];
        let temp1 = fabs(xtempi);
        let temp2 = 1.0 / sx[i];
        let stepi = pow(rnoise, 1.0 / 3.0) * fmax2(temp1, temp2);
        x[i] = xtempi + stepi;
        let fplus = obj.value(x)?;
        x[i] = xtempi - stepi;
        let fminus = obj.value(x)?;
        x[i] = xtempi;
        g[i] = (fplus - fminus) / (stepi * 2.0);
    }
    Ok(())
}

fn sndofd<O: Objective>(
    nr: usize,
    n: usize,
    xpls: &mut [f64],
    obj: &mut O,
    fpls: f64,
    a: &mut [f64],
    sx: &[f64],
    rnoise: f64,
    stepsz: &mut [f64],
    anbr: &mut [f64],
) -> Result<(), RSignal> {
    for i in 0..n {
        let xtmpi = xpls[i];
        stepsz[i] = pow(rnoise, 1.0 / 3.0) * fmax2(fabs(xtmpi), 1.0 / sx[i]);
        xpls[i] = xtmpi + stepsz[i];
        let fhat = obj.value(xpls)?;
        anbr[i] = fhat;
        xpls[i] = xtmpi;
    }
    for i in 0..n {
        let xtmpi = xpls[i];
        xpls[i] = xtmpi + stepsz[i] * 2.0;
        let fhat = obj.value(xpls)?;
        a[i + i * nr] = ((fpls - anbr[i]) + (fhat - anbr[i])) / (stepsz[i] * stepsz[i]);
        if i == 0 {
            xpls[i] = xtmpi;
            continue;
        }
        xpls[i] = xtmpi + stepsz[i];
        for j in 0..i {
            let xtmpj = xpls[j];
            xpls[j] = xtmpj + stepsz[j];
            let fhat = obj.value(xpls)?;
            a[i + j * nr] = ((fpls - anbr[i]) + (fhat - anbr[j])) / (stepsz[i] * stepsz[j]);
            xpls[j] = xtmpj;
        }
        xpls[i] = xtmpi;
    }
    Ok(())
}

fn grdchk<O: Objective>(
    n: usize,
    x: &mut [f64],
    obj: &mut O,
    f: f64,
    g: &[f64],
    typsiz: &[f64],
    sx: &[f64],
    fscale: f64,
    rnf: f64,
    analtl: f64,
    wrk1: &mut [f64],
    msg: &mut i32,
) -> Result<(), RSignal> {
    fstofd_f(n, x, obj, f, wrk1, sx, rnf)?;
    for i in 0..n {
        let gs = fmax2(fabs(f), fscale) / fmax2(fabs(x[i]), typsiz[i]);
        if fabs(g[i] - wrk1[i]) > fmax2(fabs(g[i]), gs) * analtl {
            *msg = -21;
            return Ok(());
        }
    }
    Ok(())
}

fn heschk<O: Objective>(
    nr: usize,
    n: usize,
    x: &mut [f64],
    obj: &mut O,
    f: f64,
    g: &mut [f64],
    a: &mut [f64],
    typsiz: &[f64],
    sx: &[f64],
    rnf: f64,
    analtl: f64,
    iagflg: i32,
    udiag: &mut [f64],
    wrk1: &mut [f64],
    wrk2: &mut [f64],
    msg: &mut i32,
) -> Result<(), RSignal> {
    if iagflg != 0 {
        let gcopy = g.to_vec();
        fstofd_g(nr, n, x, obj, &gcopy, a, sx, rnf, wrk1)?;
    } else {
        sndofd(nr, n, x, obj, f, a, sx, rnf, wrk1, wrk2)?;
    }
    for j in 0..n {
        udiag[j] = a[j + j * nr];
        for i in (j + 1)..n {
            a[j + i * nr] = a[i + j * nr];
        }
    }
    obj.hessian(x, a)?;
    for j in 0..n {
        let hs = fmax2(fabs(g[j]), 1.0) / fmax2(fabs(x[j]), typsiz[j]);
        if fabs(a[j + j * nr] - udiag[j]) > fmax2(fabs(udiag[j]), hs) * analtl {
            *msg = -22;
            return Ok(());
        }
        for i in (j + 1)..n {
            let temp1 = a[i + j * nr];
            let temp2 = fabs(temp1 - a[j + i * nr]);
            if temp2 > fmax2(fabs(temp1), hs) * analtl {
                *msg = -22;
                return Ok(());
            }
        }
    }
    Ok(())
}

fn opt_stop(
    n: usize,
    xpls: &[f64],
    fpls: f64,
    gpls: &[f64],
    x: &[f64],
    itncnt: i32,
    icscmx: &mut i32,
    gradtl: f64,
    steptl: f64,
    sx: &[f64],
    fscale: f64,
    itnlim: i32,
    iretcd: i32,
    mxtake: bool,
) -> i32 {
    if iretcd == 1 {
        return 3;
    }
    let d = fmax2(fabs(fpls), fscale);
    let mut rgx = 0.0;
    for i in 0..n {
        let relgrd = fabs(gpls[i]) * fmax2(fabs(xpls[i]), 1.0 / sx[i]) / d;
        if rgx < relgrd {
            rgx = relgrd;
        }
    }
    if rgx <= gradtl {
        return 1;
    }
    if itncnt == 0 {
        return 0;
    }
    let mut rsx = 0.0;
    for i in 0..n {
        let relstp = fabs(xpls[i] - x[i]) / fmax2(fabs(xpls[i]), 1.0 / sx[i]);
        if rsx < relstp {
            rsx = relstp;
        }
    }
    if rsx <= steptl {
        return 2;
    }
    if itncnt >= itnlim {
        return 4;
    }
    if !mxtake {
        *icscmx = 0;
        0
    } else {
        *icscmx += 1;
        if *icscmx < 5 { 0 } else { 5 }
    }
}

fn optchk(
    n: usize,
    x: &[f64],
    typsiz: &mut [f64],
    sx: &mut [f64],
    fscale: &mut f64,
    gradtl: f64,
    itnlim: &mut i32,
    ndigit: &mut i32,
    epsm: f64,
    dlt: &mut f64,
    iexp: &mut i32,
    iagflg: &mut i32,
    iahflg: &mut i32,
    stepmx: &mut f64,
    msg: &mut i32,
) {
    if *iagflg != 1 {
        *iagflg = 0;
    }
    if *iahflg != 1 {
        *iahflg = 0;
    }
    if *iexp != 0 {
        *iexp = 1;
    }
    if *msg / 2 % 2 == 1 && *iagflg == 0 {
        *msg = -6;
        return;
    }
    if *msg / 4 % 2 == 1 && *iahflg == 0 {
        *msg = -7;
        return;
    }
    if n == 0 {
        *msg = -1;
        return;
    }
    if n == 1 && *msg % 2 == 0 {
        *msg = -2;
        return;
    }
    for i in 0..n {
        if typsiz[i] == 0.0 {
            typsiz[i] = 1.0;
        } else if typsiz[i] < 0.0 {
            typsiz[i] = -typsiz[i];
        }
        sx[i] = 1.0 / typsiz[i];
    }
    if *stepmx <= 0.0 {
        let mut stpsiz = 0.0;
        for i in 0..n {
            stpsiz += x[i] * x[i] * sx[i] * sx[i];
        }
        *stepmx = 1000.0 * fmax2(sqrt(stpsiz), 1.0);
    }
    if *fscale == 0.0 {
        *fscale = 1.0;
    } else if *fscale < 0.0 {
        *fscale = -(*fscale);
    }
    if gradtl < 0.0 {
        *msg = -3;
        return;
    }
    if *itnlim <= 0 {
        *msg = -4;
        return;
    }
    if *ndigit == 0 {
        *msg = -5;
        return;
    } else if *ndigit < 0 {
        *ndigit = (-epsm.log10()) as i32;
    }
    if *dlt <= 0.0 {
        *dlt = -1.0;
    } else if *dlt > *stepmx {
        *dlt = *stepmx;
    }
}

fn lnsrch<O: Objective>(
    n: usize,
    x: &[f64],
    f: f64,
    g: &[f64],
    p: &mut [f64],
    xpls: &mut [f64],
    fpls: &mut f64,
    obj: &mut O,
    mxtake: &mut bool,
    iretcd: &mut i32,
    stepmx: f64,
    steptl: f64,
    sx: &[f64],
) -> Result<(), RSignal> {
    let mut firstback = true;
    let mut pfpls = 0.0_f64;
    let mut plmbda = 0.0_f64;

    let mut temp1 = 0.0;
    for i in 0..n {
        temp1 += sx[i] * sx[i] * p[i] * p[i];
    }
    let mut sln = sqrt(temp1);
    if sln > stepmx {
        let scl = stepmx / sln;
        if scl != 1.0 {
            for v in p.iter_mut().take(n) {
                *v *= scl;
            }
        }
        sln = stepmx;
    }
    let slp = ddot(n, g, p);
    let mut rln = 0.0;
    for i in 0..n {
        temp1 = fabs(p[i]) / fmax2(fabs(x[i]), 1.0 / sx[i]);
        if rln < temp1 {
            rln = temp1;
        }
    }
    let rmnlmb = steptl / rln;
    let mut lambda = 1.0_f64;

    *mxtake = false;
    *iretcd = 2;
    loop {
        for i in 0..n {
            xpls[i] = lambda.mul_add(p[i], x[i]);
        }
        *fpls = obj.value(xpls)?;

        if *fpls <= f + slp * 1e-4 * lambda {
            *iretcd = 0;
            if lambda == 1.0 && sln > stepmx * 0.99 {
                *mxtake = true;
            }
            return Ok(());
        }
        if lambda < rmnlmb {
            *iretcd = 1;
            return Ok(());
        }
        if *fpls >= f64::MAX {
            lambda *= 0.1;
            firstback = true;
        } else {
            let mut tlmbda;
            if firstback {
                tlmbda = -lambda * slp / ((*fpls - f - slp) * 2.0);
                firstback = false;
            } else {
                let t1 = crate::blas_madd(-lambda, slp, *fpls - f);
                let t2 = crate::blas_madd(-plmbda, slp, pfpls - f);
                let t3 = 1.0 / (lambda - plmbda);
                let a3 = 3.0 * t3 * (t1 / (lambda * lambda) - t2 / (plmbda * plmbda));
                let b = t3 * (t2 * lambda / (plmbda * plmbda) - t1 * plmbda / (lambda * lambda));
                let disc = b * b - a3 * slp;
                if disc > b * b {
                    tlmbda = (-b + if a3 < 0.0 { -sqrt(disc) } else { sqrt(disc) }) / a3;
                } else {
                    tlmbda = (-b + if a3 < 0.0 { sqrt(disc) } else { -sqrt(disc) }) / a3;
                }
                if tlmbda > lambda * 0.5 {
                    tlmbda = lambda * 0.5;
                }
            }
            plmbda = lambda;
            pfpls = *fpls;
            if tlmbda < lambda * 0.1 {
                lambda *= 0.1;
            } else {
                lambda = tlmbda;
            }
        }
    }
}

fn secfac(
    nr: usize,
    n: usize,
    x: &[f64],
    g: &[f64],
    a: &mut [f64],
    xpls: &[f64],
    gpls: &[f64],
    epsm: f64,
    itncnt: i32,
    rnf: f64,
    iagflg: i32,
    noupdt: &mut bool,
    s: &mut [f64],
    y: &mut [f64],
    u: &mut [f64],
    w: &mut [f64],
) {
    *noupdt = itncnt == 1;
    for i in 0..n {
        s[i] = xpls[i] - x[i];
        y[i] = gpls[i] - g[i];
    }
    let den1 = ddot(n, s, y);
    let snorm2 = dnrm2(n, s);
    let ynrm2 = dnrm2(n, y);
    if den1 < sqrt(epsm) * snorm2 * ynrm2 {
        return;
    }
    mvmltu(nr, n, a, s, u);
    let den2 = ddot(n, u, u);
    let mut alp = sqrt(den1 / den2);
    if *noupdt {
        for j in 0..n {
            u[j] *= alp;
            for i in j..n {
                a[i + j * nr] *= alp;
            }
        }
        *noupdt = false;
        // uncmin.c's `den2 = den1` here is a dead store even in the
        // original — nothing reads den2 afterwards; it documents the
        // rescaling invariant behind `alp = 1` below.
        alp = 1.0;
    }
    mvmltl(nr, n, a, u, w);
    let reltol = if iagflg == 0 { sqrt(rnf) } else { rnf };
    let mut skpupd = true;
    for i in 0..n {
        skpupd = fabs(y[i] - w[i]) < reltol * fmax2(fabs(g[i]), fabs(gpls[i]));
        if !skpupd {
            break;
        }
    }
    if skpupd {
        return;
    }
    for i in 0..n {
        w[i] = crate::blas_madd(-alp, w[i], y[i]);
    }
    alp /= den1;
    for i in 0..n {
        u[i] *= alp;
    }
    for i in 1..n {
        for j in 0..i {
            a[j + i * nr] = a[i + j * nr];
            a[i + j * nr] = 0.0;
        }
    }
    qrupdt(nr, n, a, u, w);
    for i in 1..n {
        for j in 0..i {
            a[i + j * nr] = a[j + i * nr];
        }
    }
}

pub struct NlmOutcome {
    pub minimum: f64,
    pub estimate: Vec<f64>,
    pub gradient: Vec<f64>,
    pub hessian: Option<Vec<f64>>,
    pub code: i32,
    pub iterations: i32,
    pub msg: i32,
}

/// The fdhess arrangement exactly as optimize.c invokes it for the
/// Hessian output — upper triangular filled, mirrored by the caller.
fn fdhess<O: Objective>(
    n: usize,
    x: &mut [f64],
    fval: f64,
    obj: &mut O,
    h: &mut [f64],
    step: &mut [f64],
    f: &mut [f64],
    ndigit: i32,
    typx: &[f64],
) -> Result<(), RSignal> {
    let eta = pow(10.0, -(ndigit as f64) / 3.0);
    for i in 0..n {
        step[i] = eta * fmax2(x[i], typx[i]);
        if typx[i] < 0.0 {
            step[i] = -step[i];
        }
        let tempi = x[i];
        x[i] += step[i];
        step[i] = x[i] - tempi;
        let fv = obj.value(x)?;
        f[i] = fv;
        x[i] = tempi;
    }
    for i in 0..n {
        let tempi = x[i];
        x[i] += step[i] * 2.0;
        let fii = obj.value(x)?;
        h[i + i * n] = (fval - f[i] + (fii - f[i])) / (step[i] * step[i]);
        x[i] = tempi + step[i];
        for j in (i + 1)..n {
            let tempj = x[j];
            x[j] += step[j];
            let fij = obj.value(x)?;
            h[i + j * n] = (fval - f[i] + (fij - f[j])) / (step[i] * step[j]);
            x[j] = tempj;
        }
        x[i] = tempi;
    }
    Ok(())
}

/// The method-1 line-search driver exactly as optimize.c arranges —
/// dlt 1.0, iexp 1 when Hessian calls are expensive, the secant update
/// replacing direct Hessian evaluation exactly as iexp arranges.
pub fn nlm_fit<O: Objective>(
    obj: &mut O,
    x: &mut [f64],
    typsiz: &[f64],
    fscale: f64,
    msg: i32,
    ndigit: i32,
    itnlim: i32,
    iagflg: i32,
    iahflg: i32,
    gradtl: f64,
    stepmx: f64,
    steptl: f64,
    want_hessian: bool,
) -> Result<NlmOutcome, RSignal> {
    let n = x.len();
    let nr = n;
    let epsm = f64::EPSILON;
    let mut iagflg = iagflg;
    let mut iahflg = iahflg;
    let mut iexp = if iahflg == 1 { 0 } else { 1 };
    let mut dlt = 1.0_f64;
    let mut stepmx = stepmx;
    let mut fscale = fscale;
    let mut ndigit = ndigit;
    let mut itnlim = itnlim;
    let mut msg = msg;
    let mut typsiz = typsiz.to_vec();
    let mut a = vec![0.0_f64; nr * n];
    let mut udiag = vec![0.0_f64; n];
    let mut g = vec![0.0_f64; n];
    let mut p = vec![0.0_f64; n];
    let mut sx = vec![0.0_f64; n];
    let mut wrk0 = vec![0.0_f64; n];
    let mut wrk1 = vec![0.0_f64; n];
    let mut wrk2 = vec![0.0_f64; n];
    let mut wrk3 = vec![0.0_f64; n];
    let mut xpls = vec![0.0_f64; n];
    let mut gpls = vec![0.0_f64; n];
    let mut fpls = 0.0_f64;
    // opt_stop answers itrmcd before any read exactly as the original's
    // uninitialized local arranges.
    let mut itrmcd: i32;
    let mut itncnt = 0_i32;
    let mut mxtake = false;
    let mut noupdt = false;
    let mut icscmx = 0;

    optchk(
        n,
        x,
        &mut typsiz,
        &mut sx,
        &mut fscale,
        gradtl,
        &mut itnlim,
        &mut ndigit,
        epsm,
        &mut dlt,
        &mut iexp,
        &mut iagflg,
        &mut iahflg,
        &mut stepmx,
        &mut msg,
    );
    if msg < 0 {
        return Ok(NlmOutcome {
            minimum: 0.0,
            estimate: x.to_vec(),
            gradient: vec![0.0; n],
            hessian: None,
            code: 0,
            iterations: 0,
            msg,
        });
    }

    let mut rnf = pow(10.0, -(ndigit as f64));
    rnf = fmax2(rnf, epsm);
    let mut analtl = sqrt(rnf);
    analtl = fmax2(0.1, analtl);

    let mut f = obj.value(x)?;

    if iagflg == 0 {
        fstofd_f(n, x, obj, f, &mut g, &sx, rnf)?;
    } else {
        obj.gradient(x, &mut g)?;
        if msg / 2 % 2 == 0 {
            grdchk(
                n, x, obj, f, &g, &typsiz, &sx, fscale, rnf, analtl, &mut wrk1, &mut msg,
            )?;
            if msg < 0 {
                return Ok(NlmOutcome {
                    minimum: 0.0,
                    estimate: x.to_vec(),
                    gradient: vec![0.0; n],
                    hessian: None,
                    code: 0,
                    iterations: 0,
                    msg,
                });
            }
        }
    }

    let iretcd = -1;
    itrmcd = opt_stop(
        n,
        x,
        f,
        &g,
        &wrk1,
        itncnt,
        &mut icscmx,
        gradtl,
        steptl,
        &sx,
        fscale,
        itnlim,
        iretcd,
        false,
    );
    if itrmcd == 0 {
        // evaluate Hessian at x exactly as the initial arrangement arranges
        if iexp != 0 {
            hsnint(nr, n, &mut a, &sx, 1);
        } else if iahflg == 0 {
            if iagflg != 0 {
                let gcopy = g.to_vec();
                fstofd_g(nr, n, x, obj, &gcopy, &mut a, &sx, rnf, &mut wrk1)?;
            } else {
                sndofd(nr, n, x, obj, f, &mut a, &sx, rnf, &mut wrk1, &mut wrk2)?;
            }
        } else if msg / 4 % 2 == 1 {
            obj.hessian(x, &mut a)?;
        } else {
            heschk(
                nr, n, x, obj, f, &mut g, &mut a, &typsiz, &sx, rnf, analtl, iagflg, &mut udiag,
                &mut wrk1, &mut wrk2, &mut msg,
            )?;
            if msg < 0 {
                return Ok(NlmOutcome {
                    minimum: 0.0,
                    estimate: x.to_vec(),
                    gradient: vec![0.0; n],
                    hessian: None,
                    code: 0,
                    iterations: 0,
                    msg,
                });
            }
        }

        // the iterations
        let mut step_iretcd;
        loop {
            itncnt += 1;
            // the secant branch maintains the Cholesky factor directly —
            // chlhsn re-factoring only the analytic-Hessian arrangement.
            let mut do_chlhsn = iexp == 0;
            loop {
                if do_chlhsn {
                    chlhsn(nr, n, &mut a, epsm, &sx, &mut udiag);
                }
                for i in 0..n {
                    wrk1[i] = -g[i];
                }
                lltslv(nr, n, &a, &mut p, &wrk1);
                // The reset rides the inner loop exactly as the retry
                // path arranges — lnsrch answers iretcd on every entry.
                step_iretcd = 0;
                lnsrch(
                    n,
                    x,
                    f,
                    &g,
                    &mut p,
                    &mut xpls,
                    &mut fpls,
                    obj,
                    &mut mxtake,
                    &mut step_iretcd,
                    stepmx,
                    steptl,
                    &sx,
                )?;
                if step_iretcd == 1 && iagflg == 0 {
                    iagflg = -1;
                    fstocd(n, x, obj, &sx, rnf, &mut g)?;
                    do_chlhsn = false;
                    continue;
                }
                break;
            }

            for i in 0..n {
                p[i] = xpls[i] - x[i];
            }

            match iagflg {
                -1 => {
                    fstocd(n, &mut xpls, obj, &sx, rnf, &mut gpls)?;
                }
                0 => {
                    fstofd_f(n, &mut xpls, obj, fpls, &mut gpls, &sx, rnf)?;
                }
                _ => {
                    obj.gradient(&xpls, &mut gpls)?;
                }
            }

            itrmcd = opt_stop(
                n,
                &xpls,
                fpls,
                &gpls,
                x,
                itncnt,
                &mut icscmx,
                gradtl,
                steptl,
                &sx,
                fscale,
                itnlim,
                step_iretcd,
                mxtake,
            );
            if itrmcd != 0 {
                break;
            }

            if iexp != 0 {
                secfac(
                    nr,
                    n,
                    x,
                    &g,
                    &mut a,
                    &xpls,
                    &gpls,
                    epsm,
                    itncnt,
                    rnf,
                    iagflg,
                    &mut noupdt,
                    &mut wrk0,
                    &mut wrk1,
                    &mut wrk2,
                    &mut wrk3,
                );
            } else if iahflg == 0 {
                if iagflg != 0 {
                    let gcopy = gpls.to_vec();
                    fstofd_g(nr, n, &mut xpls, obj, &gcopy, &mut a, &sx, rnf, &mut wrk1)?;
                } else {
                    sndofd(
                        nr, n, &mut xpls, obj, fpls, &mut a, &sx, rnf, &mut wrk1, &mut wrk2,
                    )?;
                }
            } else {
                obj.hessian(&xpls, &mut a)?;
            }

            f = fpls;
            x[..n].copy_from_slice(&xpls[..n]);
            g[..n].copy_from_slice(&gpls[..n]);
        }
    }

    if itrmcd == 3 {
        fpls = f;
        xpls[..n].copy_from_slice(&x[..n]);
        gpls[..n].copy_from_slice(&g[..n]);
    }

    let hessian = if want_hessian {
        let mut h = vec![0.0_f64; n * n];
        let mut step = vec![0.0_f64; n];
        let mut fv = vec![0.0_f64; n];
        fdhess(
            n, &mut xpls, fpls, obj, &mut h, &mut step, &mut fv, ndigit, &typsiz,
        )?;
        for i in 0..n {
            for j in 0..i {
                h[i + j * n] = h[j + i * n];
            }
        }
        Some(h)
    } else {
        None
    };

    Ok(NlmOutcome {
        minimum: fpls,
        estimate: xpls,
        gradient: gpls,
        hessian,
        code: itrmcd,
        iterations: itncnt,
        msg,
    })
}
