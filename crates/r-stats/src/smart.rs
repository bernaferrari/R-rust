//! Statement-level port of pinned GNU ppr.f's SMART projection-pursuit
//! regression training chain. Fortran column-major layouts and instruction
//! ordering are preserved; mutable COMMON controls arrive as one immutable
//! session-owned snapshot per invocation.

#![allow(clippy::needless_range_loop)] // Fortran ppr.f port preserves column-major indexed DO loops

use crate::supsmu::{TraceEvent, supsmu_ppr as supsmu_ppr_kernel};
use r_core::heap::StatsFortranCommon as Common;

/// Split `buf` into consecutive disjoint mutable slices of the given lengths.
fn split_mut<'a>(buf: &'a mut [f64], lens: &[usize]) -> Vec<&'a mut [f64]> {
    let mut out = Vec::with_capacity(lens.len());
    let mut rest = buf;
    for &l in lens {
        let (head, tail) = rest.split_at_mut(l);
        out.push(head);
        rest = tail;
    }
    out
}

#[inline]
fn rchkusr() {
    // Cooperative interruption is polled by the evaluator outside the numerical kernel.
}

// ---------------------------------------------------------------------------
// smart / smart1
// ---------------------------------------------------------------------------

/// `subroutine smart` — pack the model header and dispatch to `smart1`.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f smart signature
pub fn smart(
    mut par: Common,
    m: usize,
    mu: usize,
    p: usize,
    q: usize,
    n: usize,
    w: &[f64],
    x: &[f64],
    y: &[f64],
    ww: &[f64],
    smod: &mut [f64],
    sp: &mut [f64],
    dp: &mut [f64],
    edf: &mut [f64],
    trace: &mut Vec<TraceEvent>,
) -> Result<(), String> {
    smod[0] = m as f64;
    smod[1] = p as f64;
    smod[2] = q as f64;
    smod[3] = n as f64;
    // smod partitions (0-based): yb(6..6+q), ys(q+6), a, b, f, t, asr.
    let qn = q * n;
    let mut parts = split_mut(
        smod,
        &[
            5, // header: m, p, q, n, flm
            q,
            1,
            p * m,
            q * m,
            n * m,
            n * m,
            15.min(m + 1),
        ],
    );
    let asr = parts.pop().unwrap_or(&mut [][..]);
    let t = parts.pop().unwrap_or(&mut [][..]);
    let f = parts.pop().unwrap_or(&mut [][..]);
    let b = parts.pop().unwrap_or(&mut [][..]);
    let a = parts.pop().unwrap_or(&mut [][..]);
    let ys = parts.pop().unwrap_or(&mut [][..]);
    let yb = parts.pop().unwrap_or(&mut [][..]);
    let sp_parts = split_mut(sp, &[qn, 15 * n, q, 3 * p]);
    let (r, sc, bt, g) = {
        let mut sp_parts = sp_parts;
        let g = sp_parts.pop().unwrap_or(&mut [][..]);
        let bt = sp_parts.pop().unwrap_or(&mut [][..]);
        let sc = sp_parts.pop().unwrap_or(&mut [][..]);
        let r = sp_parts.pop().unwrap_or(&mut [][..]);
        (r, sc, bt, g)
    };
    let lm = smart1(
        &mut par, m, mu, p, q, n, w, x, y, ww, yb, &mut ys[0], a, b, f, t, asr, r, sc, bt, g, dp,
        edf, trace,
    )?;
    smod[4] = lm as f64; // flm
    Ok(())
}

/// `subroutine smart1` — standardize responses, fit and backfit terms.
/// Returns `lm`, the number of fitted terms (written to `smod(5)` by smart).
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f smart1 signature
fn smart1(
    par: &mut Common,
    m: usize,
    mu: usize,
    p: usize,
    q: usize,
    n: usize,
    w: &[f64],
    x: &[f64],
    y: &[f64],
    ww: &[f64],
    yb: &mut [f64],
    ys: &mut f64,
    a: &mut [f64],
    b: &mut [f64],
    f: &mut [f64],
    t: &mut [f64],
    asr: &mut [f64],
    r: &mut [f64],
    sc: &mut [f64],
    bt: &mut [f64],
    g: &mut [f64],
    dp: &mut [f64],
    edf: &mut [f64],
    trace: &mut Vec<TraceEvent>,
) -> Result<usize, String> {
    let qn = q * n;
    let mut sw = 0.0;
    for j in 0..n {
        sw += w[j];
    }
    r[..qn].copy_from_slice(&y[..qn]);
    for i in 0..q {
        let mut s = 0.0;
        for j in 0..n {
            s += w[j] * r[j * q + i];
        }
        yb[i] = s / sw;
    }
    for j in 0..n {
        for i in 0..q {
            r[j * q + i] -= yb[i];
        }
    }
    let mut ys2 = 0.0;
    for i in 0..q {
        let mut s = 0.0;
        for j in 0..n {
            let e = r[j * q + i];
            s += w[j] * e * e;
        }
        ys2 += ww[i] * s / sw;
    }
    // The Fortran negated comparison also takes this branch for NaN.
    if ys2
        .partial_cmp(&0.0)
        .is_none_or(|ordering| ordering != std::cmp::Ordering::Greater)
    {
        return Ok(0); // ys is zero: quit (flm left unset in GNU)
    }
    let ys_v = ys2.sqrt();
    *ys = ys_v;
    let s = 1.0 / ys_v;
    for v in r[..qn].iter_mut() {
        *v *= s;
    }
    // subfit adds up to m terms one at a time.
    let mut lm = subfit(
        par, m, p, q, n, w, sw, x, r, ww, a, b, f, t, asr, sc, bt, g, dp, edf, trace,
    )?;
    if par.lf > 0 {
        fulfit(
            par, lm, par.lf, p, q, n, w, sw, x, r, ww, a, b, f, t, asr, sc, bt, g, dp, edf, trace,
        )?;
    }
    loop {
        // 371: order terms by total |beta| and drop the weakest above mu.
        for l in 0..lm {
            sc[l] = (l + 1) as f64 + 0.1; // sc(l,1)
            let mut s = 0.0;
            for i in 0..q {
                s += ww[i] * b[l * q + i].abs();
            }
            sc[n + l] = -s; // sc(l,2)
        }
        let (key, rest) = sc.split_at_mut(n);
        let (perm, _) = rest.split_at_mut(n);
        sort(&mut perm[..lm], &mut key[..lm], 1, lm);
        r[..qn].copy_from_slice(&y[..qn]);
        for i in 0..q {
            for j in 0..n {
                let mut s = 0.0;
                for l in 0..lm {
                    s += b[l * q + i] * f[l * n + j];
                }
                r[j * q + i] = (r[j * q + i] - yb[i]) / ys_v - s;
            }
        }
        if lm <= mu {
            break; // 9999
        }
        let l = sc[lm - 1].trunc() as usize; // int(sc(lm,1))
        let l0 = l - 1;
        let mut asr1 = 0.0;
        for j in 0..n {
            for i in 0..q {
                r[j * q + i] += b[l0 * q + i] * f[l0 * n + j];
                let e = r[j * q + i];
                asr1 += w[j] * ww[i] * e * e;
            }
        }
        asr1 /= sw;
        asr[0] = asr1;
        if l < lm {
            for i in 0..p {
                a[l0 * p + i] = a[(lm - 1) * p + i];
            }
            for i in 0..q {
                b[l0 * q + i] = b[(lm - 1) * q + i];
            }
            for j in 0..n {
                f[l0 * n + j] = f[(lm - 1) * n + j];
                t[l0 * n + j] = t[(lm - 1) * n + j];
            }
        }
        // 591
        lm -= 1;
        fulfit(
            par, lm, par.lf, p, q, n, w, sw, x, r, ww, a, b, f, t, asr, sc, bt, g, dp, edf, trace,
        )?;
    }
    Ok(lm)
}

// ---------------------------------------------------------------------------
// subfit / fulfit
// ---------------------------------------------------------------------------

/// `subroutine subfit` — forward stepwise addition of terms.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f subfit signature
fn subfit(
    par: &mut Common,
    m: usize,
    p: usize,
    q: usize,
    n: usize,
    w: &[f64],
    sw: f64,
    x: &[f64],
    r: &mut [f64],
    ww: &[f64],
    a: &mut [f64],
    b: &mut [f64],
    f: &mut [f64],
    t: &mut [f64],
    asr: &mut [f64],
    sc: &mut [f64],
    bt: &mut [f64],
    g: &mut [f64],
    dp: &mut [f64],
    edf: &mut [f64],
    trace: &mut Vec<TraceEvent>,
) -> Result<usize, String> {
    let mut lm = 0usize;
    asr[0] = par.big;
    for _ in 1..=m {
        rchkusr();
        lm += 1;
        let asrold = asr[0];
        newb(par.big, lm, q, ww, b);
        {
            let (ac, bc, fc, tc) = (
                &mut a[(lm - 1) * p..lm * p],
                &mut b[(lm - 1) * q..lm * q],
                &mut f[(lm - 1) * n..lm * n],
                &mut t[(lm - 1) * n..lm * n],
            );
            let mut asr0 = asr[0];
            let mut edf0 = edf[0];
            let (scw, gw) = (&mut sc[..13 * n], &mut g[..2 * p]);
            onetrm(
                par, 0, p, q, n, w, sw, x, r, ww, ac, bc, fc, tc, &mut asr0, scw, gw, dp,
                &mut edf0, trace,
            )?;
            asr[0] = asr0;
            edf[0] = edf0;
        }
        for j in 0..n {
            for i in 0..q {
                r[j * q + i] -= b[(lm - 1) * q + i] * f[(lm - 1) * n + j];
            }
        }
        if lm == 1 {
            continue; // 100
        }
        if par.lf > 0 {
            if lm == m {
                return Ok(lm);
            }
            let iflsv = par.ifl;
            par.ifl = 0;
            fulfit(
                par, lm, 1, p, q, n, w, sw, x, r, ww, a, b, f, t, asr, sc, bt, g, dp, edf, trace,
            )?;
            par.ifl = iflsv;
        }
        if asr[0] <= 0.0 || (asrold - asr[0]) / asrold < par.conv {
            return Ok(lm);
        }
    }
    Ok(lm)
}

/// `subroutine fulfit` — alternating backfitting over all lm terms.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f fulfit signature
fn fulfit(
    par: &mut Common,
    lm: usize,
    lbf: i32,
    p: usize,
    q: usize,
    n: usize,
    w: &[f64],
    sw: f64,
    x: &[f64],
    r: &mut [f64],
    ww: &[f64],
    a: &mut [f64],
    b: &mut [f64],
    f: &mut [f64],
    t: &mut [f64],
    asr: &mut [f64],
    sc: &mut [f64],
    bt: &mut [f64],
    g: &mut [f64],
    dp: &mut [f64],
    edf: &mut [f64],
    trace: &mut Vec<TraceEvent>,
) -> Result<(), String> {
    if lbf <= 0 {
        return Ok(());
    }
    let mut asri = asr[0];
    let fsv = par.cutmin;
    let isv = par.mitone;
    if lbf < 3 {
        par.cutmin = 1.0;
        par.mitone = lbf - 1;
    }
    let mut iter = 0i32;
    loop {
        // 1000: outer loop
        let asrold = asri;
        iter += 1;
        for lp in 0..lm {
            for i in 0..q {
                bt[i] = b[lp * q + i];
            }
            for i in 0..p {
                g[2 * p + i] = a[lp * p + i]; // g(i,3)
            }
            for j in 0..n {
                for i in 0..q {
                    r[j * q + i] += bt[i] * f[lp * n + j];
                }
            }
            {
                // onetrm(1, ..., a=g(1,3), b=bt, f=sc(1,14), t=sc(1,15), ...)
                let (scw, sc_tail) = sc.split_at_mut(13 * n);
                let (scf, sct) = sc_tail.split_at_mut(n);
                let (gws, a3) = g[..3 * p].split_at_mut(2 * p);
                let mut edf_lp = edf[lp];
                onetrm(
                    par,
                    1,
                    p,
                    q,
                    n,
                    w,
                    sw,
                    x,
                    r,
                    ww,
                    a3,
                    bt,
                    scf,
                    sct,
                    &mut asri,
                    scw,
                    gws,
                    dp,
                    &mut edf_lp,
                    trace,
                )?;
                edf[lp] = edf_lp;
            }
            if asri < asrold {
                for i in 0..q {
                    b[lp * q + i] = bt[i];
                }
                for i in 0..p {
                    a[lp * p + i] = g[2 * p + i];
                }
                for j in 0..n {
                    f[lp * n + j] = sc[13 * n + j]; // sc(j,14)
                    t[lp * n + j] = sc[14 * n + j]; // sc(j,15)
                }
            } else {
                asri = asrold;
            }
            for j in 0..n {
                for i in 0..q {
                    r[j * q + i] -= b[lp * q + i] * f[lp * n + j];
                }
            }
        }
        if !(iter <= par.maxit && asri > 0.0 && (asrold - asri) / asrold >= par.conv) {
            break;
        }
    }
    par.cutmin = fsv;
    par.mitone = isv;
    if par.ifl > 0 {
        asr[lm] = asri;
        asr[0] = asri;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// onetrm / oneone
// ---------------------------------------------------------------------------

/// `subroutine onetrm` — fit one (projection, ridge) term to residuals `y`.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f onetrm signature
fn onetrm(
    par: &mut Common,
    jfl: i32,
    p: usize,
    q: usize,
    n: usize,
    w: &[f64],
    sw: f64,
    x: &[f64],
    y: &[f64],
    ww: &[f64],
    a: &mut [f64],
    b: &mut [f64],
    f: &mut [f64],
    t: &mut [f64],
    asr: &mut f64,
    sc: &mut [f64],
    g: &mut [f64],
    dp: &mut [f64],
    edf: &mut f64,
    trace: &mut Vec<TraceEvent>,
) -> Result<(), String> {
    let mut iter = 0i32;
    *asr = par.big;
    loop {
        // 1000
        iter += 1;
        let asrold = *asr;
        for j in 0..n {
            let mut s = 0.0;
            for i in 0..q {
                s += ww[i] * b[i] * y[j * q + i];
            }
            sc[12 * n + j] = s; // sc(j,13)
        }
        let ist = std::cmp::max(jfl, iter - 1);
        oneone(
            par, ist, p, n, w, sw, x, a, f, t, asr, sc, g, dp, edf, trace,
        )?;
        for i in 0..q {
            let mut s = 0.0;
            for j in 0..n {
                s += w[j] * y[j * q + i] * f[j];
            }
            b[i] = s / sw;
        }
        *asr = 0.0;
        for i in 0..q {
            let mut s = 0.0;
            for j in 0..n {
                // GNU's pinned AArch64 build emits fmsub for the residual,
                // rounds the square, then contracts the weighted addition:
                //   fmsub e, b, f, y
                //   fmul  e2, e, e
                //   fmadd s, w, e2, s
                // Keep those three roundings explicit; otherwise the final
                // asr/gof result drifts by one ulp even when b and f agree.
                let e = (-b[i]).mul_add(f[j], y[j * q + i]);
                let square = e * e;
                s = w[j].mul_add(square, s);
            }
            *asr += ww[i] * s / sw;
        }
        if !(q != 1 && iter <= par.maxit && *asr > 0.0 && (asrold - *asr) / asrold >= par.conv) {
            return Ok(());
        }
    }
}

/// `subroutine oneone` — alternate direction search and smoothing for one term.
/// The projection response `y(n)` aliases `sc(1,13)` exactly as in GNU.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f oneone signature
fn oneone(
    par: &mut Common,
    ist: i32,
    p: usize,
    n: usize,
    w: &[f64],
    sw: f64,
    x: &[f64],
    a: &mut [f64],
    f: &mut [f64],
    t: &mut [f64],
    asr: &mut f64,
    sc: &mut [f64],
    g: &mut [f64],
    dp: &mut [f64],
    edf: &mut f64,
    trace: &mut Vec<TraceEvent>,
) -> Result<(), String> {
    let sml = 1.0 / par.big;
    if ist <= 0 {
        if p <= 1 {
            a[0] = 1.0;
        }
        for j in 0..n {
            sc[n + j] = 1.0; // sc(j,2)
        }
        let mut parts = split_mut(sc, &[2 * n, 10 * n, n]); // c1-c2, c3-c12, y(=c13)
        let y_slice = parts.pop().unwrap_or(&mut [][..]);
        let _c3_c12 = parts.pop().unwrap_or(&mut [][..]);
        let d_slice = parts.pop().unwrap_or(&mut [][..]);
        pprdir(
            par,
            p,
            n,
            sw,
            PprdirInput {
                w,
                r: &y_slice[..], // r = y
                x,
                d: &d_slice[n..2 * n], // d = sc(1,2)
            },
            a,
            dp,
        );
    }
    let mut s = 0.0;
    for i in 0..p {
        g[i] = 0.0; // g(i,1)
        s += a[i] * a[i];
    }
    s = 1.0 / s.sqrt();
    for i in 0..p {
        a[i] *= s;
    }
    let mut iter = 0i32;
    *asr = par.big;
    let mut cut = 1.0;
    'outer: loop {
        // 100
        iter += 1;
        let asrold = *asr;
        let mut s;
        let mut rejected = false;
        'inner: loop {
            // 60
            s = 0.0;
            for i in 0..p {
                g[p + i] = a[i] + g[i]; // g(i,2)
                s += g[p + i] * g[p + i];
            }
            s = 1.0 / s.sqrt();
            for i in 0..p {
                g[p + i] *= s;
            }
            for j in 0..n {
                sc[j] = (j + 1) as f64 + 0.1; // sc(j,1)
                let mut s = 0.0;
                for i in 0..p {
                    s += g[p + i] * x[j * p + i];
                }
                sc[10 * n + j] = s; // sc(j,11)
            }
            {
                // sort(sc(1,11), sc, 1, n): v is column 11, a is column 1.
                let (key, rest) = sc.split_at_mut(10 * n);
                sort(&mut rest[..n], &mut key[..n], 1, n);
            }
            for j in 0..n {
                let k = sc[j].trunc() as usize - 1; // int(sc(j,1))
                sc[n + j] = sc[12 * n + k]; // sc(j,2) = y(k)
                sc[2 * n + j] = w[k].max(sml); // sc(j,3)
            }
            {
                // supsmu(n, sc(1,11), sc(1,2), sc(1,3), 1, span, alpha,
                //        sc(1,12), sc(1,4), edf)
                let mut parts = split_mut(sc, &[n, n, n, 7 * n, n, n]); // c1,c2,c3,c4-c10,c11,c12
                let c12 = parts.pop().unwrap_or(&mut [][..]);
                let c11 = parts.pop().unwrap_or(&mut [][..]);
                let c4_c10 = parts.pop().unwrap_or(&mut [][..]);
                let c3 = parts.pop().unwrap_or(&mut [][..]);
                let c2 = parts.pop().unwrap_or(&mut [][..]);
                supsmu_ppr_kernel(
                    par,
                    n,
                    &c11[..],
                    &c2[..],
                    &c3[..],
                    par.span,
                    par.alpha,
                    &mut c12[..],
                    &mut c4_c10[..],
                    edf,
                    trace,
                )
                .map_err(|error| error.to_string())?;
            }
            s = 0.0;
            for j in 0..n {
                let e = sc[n + j] - sc[11 * n + j]; // sc(j,2) - sc(j,12)
                s += sc[2 * n + j] * e * e;
            }
            s /= sw;
            if s < *asr {
                break 'inner; // 140
            }
            cut *= 0.5;
            if cut < par.cutmin {
                rejected = true;
                break 'inner; // 199
            }
            for i in 0..p {
                g[i] *= cut;
            }
            // goto 60
        }
        if rejected {
            break 'outer; // 199
        }
        // 140
        *asr = s;
        cut = 1.0;
        a[..p].copy_from_slice(&g[p..p + p]);
        for j in 0..n {
            let k = sc[j].trunc() as usize - 1;
            t[k] = sc[10 * n + j];
            f[k] = sc[11 * n + j];
        }
        if *asr <= 0.0 || (asrold - *asr) / asrold < par.conv {
            break 'outer; // 199
        }
        if iter > par.mitone || p <= 1 {
            break 'outer; // 199
        }
        {
            // pprder(n, sc(1,11), sc(1,12), sc(1,3), fdel, sc(1,4), sc(1,5))
            let mut parts = split_mut(sc, &[n, n, n, 4 * n, 5 * n]); // c1,c2,c3,c4-c7,c8-c12
            let c8_c12 = parts.pop().unwrap_or(&mut [][..]);
            let c4_c7 = parts.pop().unwrap_or(&mut [][..]);
            let c3 = parts.pop().unwrap_or(&mut [][..]);
            let (d, sc5) = c4_c7.split_at_mut(n);
            pprder(
                n,
                &c8_c12[3 * n..4 * n], // x = sc(1,11)
                &c8_c12[4 * n..5 * n], // s = sc(1,12)
                &c3[..],               // w = sc(1,3)
                par.fdel,
                &mut d[..],   // d = sc(1,4)
                &mut sc5[..], // sc = sc(1,5) (n,3)
            )?;
        }
        for j in 0..n {
            let k = sc[j].trunc() as usize - 1;
            sc[4 * n + j] = sc[12 * n + j] - f[j]; // sc(j,5) = y(j)-f(j)
            sc[5 * n + k] = sc[3 * n + j]; // sc(k,6) = sc(j,4)
        }
        {
            // pprdir(p,n,w,sw,sc(1,5),x,sc(1,6),g,dp)
            let mut parts = split_mut(sc, &[5 * n, n, 7 * n]); // c1-c5, c6, c7-c13
            let _c7_c13 = parts.pop().unwrap_or(&mut [][..]);
            let c6 = parts.pop().unwrap_or(&mut [][..]);
            let c1_c5 = parts.pop().unwrap_or(&mut [][..]);
            pprdir(
                par,
                p,
                n,
                sw,
                PprdirInput {
                    w,
                    r: &c1_c5[4 * n..5 * n], // r = sc(1,5)
                    x,
                    d: &c6[..], // d = sc(1,6)
                },
                &mut g[..p], // e = g(1,1)
                dp,
            );
        }
        // goto 100
    }
    // 199: center f and scale to unit weighted variance
    let mut s = 0.0;
    let mut v = 0.0;
    for j in 0..n {
        s += w[j] * f[j];
    }
    s /= sw;
    for j in 0..n {
        f[j] -= s;
        v += w[j] * f[j] * f[j];
    }
    if v > 0.0 {
        let vi = 1.0 / (v / sw).sqrt();
        for j in 0..n {
            f[j] *= vi;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// pprdir / ppconj
// ---------------------------------------------------------------------------

/// Immutable vector operands of GNU's `pprdir` subroutine. The field names
/// retain the Fortran letters because the indexing layout below is audited
/// statement-by-statement against ppr.f.
struct PprdirInput<'a> {
    w: &'a [f64],
    r: &'a [f64],
    x: &'a [f64],
    d: &'a [f64],
}

/// `subroutine pprdir` — optimal projection direction via conjugate gradients.
fn pprdir(
    par: &Common,
    p: usize,
    n: usize,
    sw: f64,
    input: PprdirInput<'_>,
    e: &mut [f64],
    g: &mut [f64],
) {
    let PprdirInput { w, r, x, d } = input;
    let m1 = p * (p + 1) / 2;
    let m2 = m1 + p;
    for i in 0..p {
        let mut s = 0.0;
        for j in 0..n {
            s += w[j] * d[j] * x[j * p + i];
        }
        e[i] = s / sw;
    }
    let mut k = 0usize;
    for j in 0..p {
        let mut s = 0.0;
        for l in 0..n {
            s += w[l] * r[l] * (d[l] * x[l * p + j] - e[j]);
        }
        g[m1 + j] = s / sw;
        for i in 0..=j {
            let mut s = 0.0;
            for l in 0..n {
                s += w[l] * (d[l] * x[l * p + i] - e[i]) * (d[l] * x[l * p + j] - e[j]);
            }
            k += 1;
            g[k - 1] = s / sw;
        }
    }
    ppconj(p, g, par.cjeps, par.mitcj);
    e[..p].copy_from_slice(&g[m2..m2 + p]);
}

/// `subroutine ppconj` — conjugate gradient solution of g·x = c.
/// Layout within `g`: packed matrix (1..m1), c (m1+1..m1+p), x (m2+1..m2+p),
/// workspace sc(p,4) at m2+p+1.
fn ppconj(p: usize, g: &mut [f64], eps: f64, maxit: i32) {
    let m1 = p * (p + 1) / 2;
    let m2 = m1 + p;
    let scb = m2 + p; // sc(i,c) = g[scb + (c-1)*p + i]
    #[inline]
    fn diag(g: &[f64], i: usize) -> f64 {
        g[i * (i + 1) / 2 + i]
    }
    #[inline]
    fn off(g: &[f64], i: usize, j: usize) -> f64 {
        // g(i*(i-1)/2+j) for j < i (1-based): packed A(i,j) sits at
        // i*(i+1)/2+j in 0-based offsets (column j+1 block, row i).
        g[i * (i + 1) / 2 + j]
    }
    for i in 0..p {
        g[m2 + i] = 0.0; // x(i)
        g[scb + p + i] = 0.0; // sc(i,2)
    }
    let mut nit = 0i32;
    loop {
        // 11321
        nit += 1;
        let mut h = 0.0;
        let mut beta = 0.0;
        for i in 0..p {
            g[scb + 3 * p + i] = g[m2 + i]; // sc(i,4) = x(i)
            let mut s = diag(g, i) * g[m2 + i];
            for j in 0..i {
                s += off(g, i, j) * g[m2 + j];
            }
            for j in (i + 1)..p {
                s += off(g, j, i) * g[m2 + j];
            }
            g[scb + i] = s - g[m1 + i]; // sc(i,1)
            h += g[scb + i] * g[scb + i];
        }
        if h <= 0.0 {
            return;
        }
        let mut broke = false;
        for _iter in 0..p {
            for i in 0..p {
                g[scb + p + i] = beta * g[scb + p + i] - g[scb + i]; // sc(i,2)
            }
            let mut t = 0.0;
            for i in 0..p {
                let mut s = diag(g, i) * g[scb + p + i];
                for j in 0..i {
                    s += off(g, i, j) * g[scb + p + j];
                }
                for j in (i + 1)..p {
                    s += off(g, j, i) * g[scb + p + j];
                }
                g[scb + 2 * p + i] = s; // sc(i,3)
                t += s * g[scb + p + i];
            }
            let alpha = h / t;
            let mut s = 0.0;
            for i in 0..p {
                g[m2 + i] += alpha * g[scb + p + i]; // x(i)
                g[scb + i] += alpha * g[scb + 2 * p + i];
                s += g[scb + i] * g[scb + i];
            }
            if s <= 0.0 {
                broke = true;
                break; // 11362
            }
            beta = s / h;
            h = s;
        }
        let _ = broke;
        // 11362
        let mut s = 0.0_f64;
        for i in 0..p {
            s = s.max((g[m2 + i] - g[scb + 3 * p + i]).abs());
        }
        if !(s >= eps && nit < maxit) {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// pprder / pool
// ---------------------------------------------------------------------------

/// `subroutine pprder` — derivatives of the smoothed curve via pooled points.
/// All indices below are 1-based in the local variables, matching ppr.f.
fn pprder(
    n: usize,
    x: &[f64],
    s_: &[f64],
    w_: &[f64],
    fdel: f64,
    d: &mut [f64],
    sc: &mut [f64],
) -> Result<(), String> {
    // sc is (n,3): sc(i,c) = sc[(c-1)*n + i-1]
    #[inline]
    fn c1(sc: &[f64], i: usize) -> f64 {
        sc[i - 1]
    }
    #[inline]
    fn c2(sc: &[f64], n: usize, i: usize) -> f64 {
        sc[n + i - 1]
    }
    if x[n - 1] <= x[0] {
        for j in 1..=n {
            d[j - 1] = 0.0;
        }
        return Ok(());
    }
    let mut i = (n / 4).max(1); // GNU reads x(0) for n < 4 (undefined); clamp
    let mut j = (3 * i).min(n);
    let mut scale = x[j - 1] - x[i - 1];
    while scale <= 0.0 {
        if j < n {
            j += 1;
        }
        if i > 1 {
            i -= 1;
        }
        scale = x[j - 1] - x[i - 1];
    }
    let del = fdel * scale * 2.0;
    for jj in 1..=n {
        sc[jj - 1] = x[jj - 1];
        sc[n + jj - 1] = s_[jj - 1];
        sc[2 * n + jj - 1] = w_[jj - 1];
    }
    pool(n, sc, del);
    let mut bc = 0usize;
    let mut br: usize;
    let mut er = 0usize;
    let mut bl = 0usize;
    let mut el = 0usize;
    let mut ec = 0usize;
    loop {
        // 11481
        br = er + 1;
        er = br;
        // 11491: extend er while x values coincide with x(br)
        while er < n && c1(sc, br) == c1(sc, er + 1) {
            er += 1;
        }
        if br == 1 {
            bl = br;
            el = er;
            continue; // goto 11481
        }
        if bc == 0 {
            bc = br;
            ec = er;
            for jj in bl..=el {
                d[jj - 1] = (c2(sc, n, bc) - c2(sc, n, bl)) / (c1(sc, bc) - c1(sc, bl));
            }
            continue; // goto 11481
        }
        // sanity check needed for PR#13517
        if br > n {
            return Err("br is too large".to_string());
        }
        for jj in bc..=ec {
            d[jj - 1] = (c2(sc, n, br) - c2(sc, n, bl)) / (c1(sc, br) - c1(sc, bl));
        }
        if er == n {
            for jj in br..=er {
                d[jj - 1] = (c2(sc, n, br) - c2(sc, n, bc)) / (c1(sc, br) - c1(sc, bc));
            }
            return Ok(()); // 11482
        }
        bl = bc;
        el = ec;
        bc = br;
        ec = er;
    }
}

/// `subroutine pool` — pool adjacent points closer than `del`.
/// Operates in place on the (n,3) workspace [x, y, w].
fn pool(n: usize, sc: &mut [f64], del: f64) {
    #[inline]
    fn x(sc: &[f64], i: usize) -> f64 {
        sc[i - 1]
    }
    #[inline]
    fn y(sc: &[f64], n: usize, i: usize) -> f64 {
        sc[n + i - 1]
    }
    #[inline]
    fn w(sc: &[f64], n: usize, i: usize) -> f64 {
        sc[2 * n + i - 1]
    }
    let mut bb;
    let mut eb = 0usize;
    'outer: loop {
        // 11621
        if eb >= n {
            return; // 11622
        }
        bb = eb + 1;
        eb = bb;
        // 11631: pool identical abscissae into [bb..eb]
        while eb < n && x(sc, bb) == x(sc, eb + 1) {
            eb += 1;
        }
        if eb < n && x(sc, eb + 1) - x(sc, eb) < del {
            // 11711: candidate right run
            let br = eb + 1;
            let mut er = br;
            while er < n && x(sc, er + 1) == x(sc, br) {
                er += 1;
            }
            if er >= n || x(sc, er + 1) - x(sc, er) >= x(sc, eb + 1) - x(sc, eb) {
                eb = er;
                let pw = w(sc, n, bb) + w(sc, n, eb);
                let px = (x(sc, bb) * w(sc, n, bb) + x(sc, eb) * w(sc, n, eb)) / pw;
                let py = (y(sc, n, bb) * w(sc, n, bb) + y(sc, n, eb) * w(sc, n, eb)) / pw;
                for i in bb..=eb {
                    sc[i - 1] = px;
                    sc[n + i - 1] = py;
                    sc[2 * n + i - 1] = pw;
                }
            } else {
                continue 'outer; // right run is tighter: pool it first
            }
        }
        // 11761: backward merge loop
        loop {
            if bb <= 1 {
                break; // 11762
            }
            if x(sc, bb) - x(sc, bb - 1) >= del {
                break; // 11762
            }
            let mut bl = bb - 1;
            let el = bl;
            while bl > 1 && x(sc, bl - 1) == x(sc, el) {
                bl -= 1;
            }
            bb = bl;
            let pw = w(sc, n, bb) + w(sc, n, eb);
            let px = (x(sc, bb) * w(sc, n, bb) + x(sc, eb) * w(sc, n, eb)) / pw;
            let py = (y(sc, n, bb) * w(sc, n, bb) + y(sc, n, eb) * w(sc, n, eb)) / pw;
            for i in bb..=eb {
                sc[i - 1] = px;
                sc[n + i - 1] = py;
                sc[2 * n + i - 1] = pw;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// newb
// ---------------------------------------------------------------------------

/// `subroutine newb` — initial ridge loadings for term `lm`.
fn newb(big: f64, lm: usize, q: usize, ww: &[f64], b: &mut [f64]) {
    let sml = 1.0 / big;
    // Fortran writes column lm of b(q,m): b(i,lm) = b[(lm-1)*q + i].
    let c = (lm - 1) * q;
    if q == 1 {
        b[c] = 1.0;
        return;
    }
    if lm == 1 {
        for i in 0..q {
            b[c + i] = (i + 1) as f64;
        }
        return;
    }
    let lm1 = lm - 1;
    for i in 0..q {
        b[c + i] = 0.0;
    }
    let mut t = 0.0;
    for i in 0..q {
        let mut s = 0.0;
        for l in 0..lm1 {
            s += b[l * q + i].abs();
        }
        b[c + i] = s;
        t += s;
    }
    for i in 0..q {
        b[c + i] = ww[i] * (t - b[c + i]);
    }
    let l1 = if lm > q { lm - q + 1 } else { 1 };
    for l in l1..=lm1 {
        let mut s = 0.0;
        let mut t = 0.0;
        for i in 0..q {
            s += ww[i] * b[c + i] * b[(l - 1) * q + i];
            t += ww[i] * b[(l - 1) * q + i] * b[(l - 1) * q + i];
        }
        s /= t.sqrt();
        for i in 0..q {
            b[c + i] -= s * b[(l - 1) * q + i];
        }
    }
    for i in 1..q {
        if (b[c + i - 1] - b[c + i]).abs() > sml {
            return;
        }
    }
    for i in 0..q {
        b[c + i] = (i + 1) as f64;
    }
}

// ---------------------------------------------------------------------------
// sort (CACM #347, R. C. Singleton — modified Hoare quicksort)
// ---------------------------------------------------------------------------

/// `subroutine sort(v, a, ii, jj)` — permutation `a` sorting `v` increasingly.
/// `v` and `a` are disjoint slices; indices `ii..jj` are 1-based inclusive.
pub(crate) fn sort(v: &mut [f64], a: &mut [f64], ii: usize, jj: usize) {
    #[inline]
    fn va(buf: &mut [f64], i: usize) -> f64 {
        buf[i - 1]
    }
    let mut iu = [0i32; 20];
    let mut il = [0i32; 20];
    let mut m = 1usize;
    let mut i = ii;
    let mut j = jj;
    // states: 10 (outer), 20 (partition), 80 (pop), 90 (dispatch), 100 (insert)
    let mut t: i64;
    let mut vt: f64;
    let mut tt: i64;
    let mut vtt: f64;
    let mut k: usize;
    let mut l: usize;
    let mut state = 10;
    loop {
        match state {
            10 => {
                if i >= j {
                    state = 80;
                } else {
                    state = 20;
                }
            }
            20 => {
                k = i;
                let ij = (j + i) / 2;
                t = a[ij - 1].trunc() as i64;
                vt = v[ij - 1];
                if v[i - 1] > vt {
                    a[ij - 1] = a[i - 1];
                    a[i - 1] = t as f64;
                    t = a[ij - 1].trunc() as i64;
                    v[ij - 1] = v[i - 1];
                    v[i - 1] = vt;
                    vt = v[ij - 1];
                }
                l = j;
                if v[j - 1] < vt {
                    a[ij - 1] = a[j - 1];
                    a[j - 1] = t as f64;
                    t = a[ij - 1].trunc() as i64;
                    v[ij - 1] = v[j - 1];
                    v[j - 1] = vt;
                    vt = v[ij - 1];
                    if v[i - 1] > vt {
                        a[ij - 1] = a[i - 1];
                        a[i - 1] = t as f64;
                        v[ij - 1] = v[i - 1];
                        v[i - 1] = vt;
                        vt = v[ij - 1];
                    }
                }
                'part: loop {
                    // 50
                    loop {
                        l -= 1;
                        if !(l >= 1 && va(v, l) > vt) {
                            break;
                        }
                    }
                    tt = a[l - 1].trunc() as i64;
                    vtt = v[l - 1];
                    // 60
                    loop {
                        k += 1;
                        if !(k <= jj && va(v, k) < vt) {
                            break;
                        }
                    }
                    if k > l {
                        break 'part;
                    }
                    a[l - 1] = a[k - 1];
                    a[k - 1] = tt as f64;
                    v[l - 1] = v[k - 1];
                    v[k - 1] = vtt;
                }
                if (l as i64 - i as i64) <= (j as i64 - k as i64) {
                    il[m - 1] = k as i32;
                    iu[m - 1] = j as i32;
                    j = l;
                } else {
                    il[m - 1] = i as i32;
                    iu[m - 1] = l as i32;
                    i = k;
                }
                m += 1;
                state = 90;
            }
            80 => {
                m -= 1;
                if m == 0 {
                    return;
                }
                i = il[m - 1] as usize;
                j = iu[m - 1] as usize;
                state = 90;
            }
            90 => {
                if (j as i64 - i as i64) > 10 {
                    state = 20;
                } else if i == ii {
                    state = 10;
                } else {
                    i -= 1;
                    state = 100;
                }
            }
            100 => loop {
                // insertion
                i += 1;
                if i == j {
                    state = 80;
                    break;
                }
                t = a[i].trunc() as i64; // a(i+1)
                vt = v[i]; // v(i+1)
                if v[i - 1] <= vt {
                    continue;
                }
                k = i;
                loop {
                    // 110
                    a[k] = a[k - 1];
                    v[k] = v[k - 1];
                    k -= 1;
                    if k == 0 || vt >= v[k - 1] {
                        break;
                    }
                }
                a[k] = t as f64;
                v[k] = vt;
            },
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_simple_probe_is_bit_exact_and_forwards_trace_events() {
        let (m, mu, p, q, n) = (1, 1, 1, 1, 5);
        let w = vec![1.0; n];
        let x: Vec<f64> = (1..=n).map(|value| value as f64).collect();
        let y = vec![1.1, 1.9, 3.2, 3.8, 5.1];
        let ww = vec![1.0; q];
        let mut smod = vec![0.0; 22];
        let mut sp = vec![0.0; 84];
        let mut dp = vec![0.0; 7];
        let mut edf = vec![0.0; m];
        let mut common = Common::default();
        common.setppr(0.0, 0.0, 2, -1, 5.0, 1.0);
        let mut trace = Vec::new();

        smart(
            common, m, mu, p, q, n, &w, &x, &y, &ww, &mut smod, &mut sp, &mut dp, &mut edf,
            &mut trace,
        )
        .expect("pinned SMART probe");

        assert_eq!(smod[6].to_bits(), 0x3ff6_85e9_4031_9fac); // ys
        assert_eq!(smod[19].to_bits(), 0x3f86_1df8_c3f4_02e8); // asr(1)
        assert_eq!(smod[20].to_bits(), 0x3f86_1df8_c3f4_02e8); // asr(2)
        assert_eq!(trace.len(), 16);
        let spans = [0.05, 0.2, 0.2, 0.2, 0.5, 0.2, 0.2, 0.05];
        let ipers = [1, -1, 1, -1, 1, -1, -1, -1];
        for (index, event) in trace.iter().enumerate() {
            let TraceEvent::Smooth { span, iper, .. } = event else {
                panic!("supsmu dispatch must emit smooth events");
            };
            assert_eq!(*span, spans[index % spans.len()]);
            assert_eq!(*iper, ipers[index % ipers.len()]);
        }
    }
}
