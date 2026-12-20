// Fortran subroutine signatures and strided index arithmetic are kept
// exactly as the reference port arranges them — iterator rewrites would
// obscure the translation and risk altering empty-range and bounds
// behavior of the original DO loops.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use super::*;
// Match the reference build's contraction of products within a single
// expression. Rounding a product early changes the projected search
// direction and can turn convergence into a failed line search.
use crate::matrix_madd;

pub(crate) fn cauchy(
    n: i32,
    x: &[f64],
    l: &[f64],
    u: &[f64],
    nbd: &[i32],
    g: &[f64],
    iorder: &mut [i32],
    iwhere: &mut [i32],
    t: &mut [f64],
    d: &mut [f64],
    xcp: &mut [f64],
    m: i32,
    wy: &[f64],
    ws: &[f64],
    sy: &[f64],
    wt: &[f64],
    theta: &f64,
    col: &i32,
    head: &i32,
    p: &mut [f64],
    c: &mut [f64],
    wbp: &mut [f64],
    v: &mut [f64],
    nint: &mut i32,
    iprint: i32,
    sbgnrm: &f64,
    info: &mut i32,
    epsmch: &f64,
) {
    {
        let n_i = n as usize;
        let m_i = m as usize;
        let col2 = *col * 2;
        let mut bkmin = 0.0_f64;
        let mut f1 = 0.0_f64;
        // The Fortran leaves these locals uninitialized and assigns each
        // before first use exactly as the flow below arranges; the reads
        // never observe an uninitialized value.
        let mut f2: f64;
        let mut dibp: f64;
        let mut zibp: f64;
        let mut neggi: f64;
        let mut tsum: f64;
        let mut dt: f64;
        let mut tj: f64;
        let mut tj0: f64;
        let mut dtm: f64;
        let mut wmc: f64;
        let mut wmp: f64;
        let mut wmw: f64;
        let mut ibp: i32;
        let mut iter: i32;
        let mut nfree = n + 1;
        let mut nbreak = 0i32;
        let mut nleft: i32;
        let mut ibkmin = 0i32;
        let mut bnded = 1i32;

        if *sbgnrm <= 0.0 {
            if iprint >= 0 {
                eprintln!("Subgnorm = 0.  GCP = X.");
            }
            dcopy(n, x, 1, xcp, 1);
            return;
        }
        if iprint >= 99 {
            eprintln!("\n---------------- CAUCHY entered-------------------\n");
        }

        for i in 0..col2 as usize {
            p[i] = 0.0;
        }

        for i in 0..n_i {
            neggi = -g[i];
            let iw = iwhere[i];
            if iw != 3 && iw != -1 {
                let tl = if nbd[i] <= 2 { x[i] - l[i] } else { 0.0 };
                let tu = if nbd[i] >= 2 { u[i] - x[i] } else { 0.0 };
                let xlower = nbd[i] <= 2 && tl <= 0.0;
                let xupper = nbd[i] >= 2 && tu <= 0.0;
                iwhere[i] = 0;
                if xlower {
                    if neggi <= 0.0 {
                        iwhere[i] = 1;
                    }
                } else if xupper {
                    if neggi >= 0.0 {
                        iwhere[i] = 2;
                    }
                } else {
                    if fabs(neggi) <= 0.0 {
                        iwhere[i] = -3;
                    }
                }
            }

            let mut pointr = (*head - 1) as usize;
            let iw = iwhere[i];
            if iw != 0 && iw != -1 {
                d[i] = 0.0;
            } else {
                d[i] = neggi;
                f1 = matrix_madd(-neggi, neggi, f1);
                for j in 0..*col as usize {
                    p[j] = matrix_madd(wy[i + pointr * n_i], neggi, p[j]);
                    let pj = &mut p[*col as usize + j];
                    *pj = matrix_madd(ws[i + pointr * n_i], neggi, *pj);
                    pointr = (pointr + 1) % m_i;
                }
                if nbd[i] <= 2 && nbd[i] != 0 && neggi < 0.0 {
                    nbreak += 1;
                    iorder[(nbreak - 1) as usize] = (i + 1) as i32;
                    let tl = x[i] - l[i];
                    t[(nbreak - 1) as usize] = tl / (-neggi);
                    if nbreak == 1 || t[(nbreak - 1) as usize] < bkmin {
                        bkmin = t[(nbreak - 1) as usize];
                        ibkmin = nbreak;
                    }
                } else if nbd[i] >= 2 && neggi > 0.0 {
                    nbreak += 1;
                    iorder[(nbreak - 1) as usize] = (i + 1) as i32;
                    let tu = u[i] - x[i];
                    t[(nbreak - 1) as usize] = tu / neggi;
                    if nbreak == 1 || t[(nbreak - 1) as usize] < bkmin {
                        bkmin = t[(nbreak - 1) as usize];
                        ibkmin = nbreak;
                    }
                } else {
                    nfree -= 1;
                    iorder[(nfree - 1) as usize] = (i + 1) as i32;
                    if fabs(neggi) > 0.0 {
                        bnded = 0;
                    }
                }
            }
        }

        if *theta != 1.0 {
            dscal(*col, *theta, &mut p[*col as usize..], 1);
        }
        dcopy(n, x, 1, xcp, 1);
        if nbreak == 0 && nfree == n + 1 {
            if iprint > 100 {
                eprint!("Cauchy X =  ");
                for i in 0..n_i {
                    eprint!("{} ", xcp[i]);
                }
                eprintln!();
            }
            return;
        }

        for j in 0..col2 as usize {
            c[j] = 0.0;
        }
        f2 = -*theta * f1;
        let f2_org = f2;
        if *col > 0 {
            bmv(m, sy, wt, col, p, v, info);
            if *info != 0 {
                return;
            }
            f2 -= ddot(col2, v, 1, p, 1);
        }
        dtm = -f1 / f2;
        tsum = 0.0;
        *nint = 1;
        if iprint >= 99 {
            eprintln!("There are {}  breakpoints", nbreak);
        }

        if nbreak == 0 {
            // goto L888
        } else {
            nleft = nbreak;
            iter = 1;
            tj = 0.0;
            loop {
                tj0 = tj;
                if iter == 1 {
                    tj = bkmin;
                    ibp = iorder[(ibkmin - 1) as usize];
                } else {
                    if iter == 2 && ibkmin != nbreak {
                        t[(ibkmin - 1) as usize] = t[(nbreak - 1) as usize];
                        iorder[(ibkmin - 1) as usize] = iorder[(nbreak - 1) as usize];
                    }
                    hpsolb(nleft, t, iorder, iter - 2);
                    tj = t[(nleft - 1) as usize];
                    ibp = iorder[(nleft - 1) as usize];
                }
                dt = tj - tj0;
                if dt != 0.0 && iprint >= 100 {
                    eprintln!(
                        "\nPiece    {:3} f1, f2 at start point {:11.4e} {:11.4e}",
                        *nint, f1, f2
                    );
                    eprintln!("Distance to the next break point =  {:11.4e}", dt);
                    eprintln!("Distance to the stationary point =  {:11.4e}", dtm);
                }
                if dtm < dt {
                    break;
                }

                tsum += dt;
                nleft -= 1;
                iter += 1;
                dibp = d[(ibp - 1) as usize];
                d[(ibp - 1) as usize] = 0.0;
                if dibp > 0.0 {
                    zibp = u[(ibp - 1) as usize] - x[(ibp - 1) as usize];
                    xcp[(ibp - 1) as usize] = u[(ibp - 1) as usize];
                    iwhere[(ibp - 1) as usize] = 2;
                } else {
                    zibp = l[(ibp - 1) as usize] - x[(ibp - 1) as usize];
                    xcp[(ibp - 1) as usize] = l[(ibp - 1) as usize];
                    iwhere[(ibp - 1) as usize] = 1;
                }
                if iprint >= 100 {
                    eprintln!("Variable  {}  is fixed.", ibp);
                }
                if nleft == 0 && nbreak == n {
                    dtm = dt;
                    break;
                }

                *nint += 1;
                let dibp2 = dibp * dibp;
                let change = matrix_madd(dt, f2, dibp2);
                f1 += matrix_madd(-*theta * dibp, zibp, change);
                f2 = matrix_madd(-*theta, dibp2, f2);
                if *col > 0 {
                    daxpy(col2, dt, p, 1, c, 1);
                    let mut pointr = (*head - 1) as usize;
                    for j in 0..*col as usize {
                        wbp[j] = wy[(ibp - 1) as usize + pointr * n_i];
                        wbp[*col as usize + j] = *theta * ws[(ibp - 1) as usize + pointr * n_i];
                        pointr = (pointr + 1) % m_i;
                    }
                    bmv(m, sy, wt, col, wbp, v, info);
                    if *info != 0 {
                        return;
                    }
                    wmc = ddot(col2, c, 1, v, 1);
                    wmp = ddot(col2, p, 1, v, 1);
                    wmw = ddot(col2, wbp, 1, v, 1);
                    daxpy(col2, -dibp, wbp, 1, p, 1);
                    f1 = matrix_madd(dibp, wmc, f1);
                    f2 += matrix_madd(2.0 * dibp, wmp, -dibp2 * wmw);
                }
                let f2_floor = *epsmch * f2_org;
                if f2 < f2_floor {
                    f2 = f2_floor;
                }
                if nleft > 0 {
                    dtm = -f1 / f2;
                    // continue
                } else if bnded != 0 {
                    f1 = 0.0;
                    f2 = 0.0;
                    dtm = 0.0;
                    break;
                } else {
                    dtm = -f1 / f2;
                    break;
                }
            }
        }

        // L888
        if iprint >= 99 {
            eprintln!("\nGCP found in this segment");
            eprintln!(
                "Piece    {:3} f1, f2 at start point {:11.4e} {:11.4e}",
                *nint, f1, f2
            );
            eprintln!("Distance to the stationary point =  {:11.4e}", dtm);
        }
        if dtm <= 0.0 {
            dtm = 0.0;
        }
        tsum += dtm;
        daxpy(n, tsum, d, 1, xcp, 1);
        // L999
        if *col > 0 {
            daxpy(col2, dtm, p, 1, c, 1);
        }
        if iprint >= 100 {
            eprint!("Cauchy X =  ");
            for i in 0..n_i {
                eprint!("{} ", xcp[i]);
            }
            eprintln!();
        }
        if iprint >= 99 {
            eprintln!("\n---------------- exit CAUCHY----------------------\n");
        }
    }
}

// =====================================================================
// cmprlb
// =====================================================================

pub(crate) fn cmprlb(
    n: i32,
    m: i32,
    x: &[f64],
    g: &[f64],
    ws: &[f64],
    wy: &[f64],
    sy: &[f64],
    wt: &[f64],
    z: &[f64],
    r: &mut [f64],
    wa: &mut [f64],
    indx: &[i32],
    theta: &f64,
    col: &i32,
    head: &i32,
    nfree: &i32,
    cnstnd: &i32,
    info: &mut i32,
) {
    {
        let n_i = n as usize;
        let m_i = m as usize;
        let col_v = *col;
        if *cnstnd == 0 && col_v > 0 {
            for i in 0..n_i {
                r[i] = -g[i];
            }
        } else {
            let n_f = *nfree;
            for i in 0..n_f as usize {
                let k = (indx[i] - 1) as usize;
                r[i] = matrix_madd(-*theta, z[k] - x[k], -g[k]);
            }
            let (wa_out, wa_in) = wa.split_at_mut((2 * m) as usize);
            bmv(m, sy, wt, col, wa_in, wa_out, info);
            if *info != 0 {
                *info = -8;
                return;
            }
            let mut pointr = (*head - 1) as usize;
            for j in 0..col_v as usize {
                let a1 = wa[j];
                let a2 = *theta * wa[col_v as usize + j];
                for i in 0..n_f as usize {
                    let k = (indx[i] - 1) as usize;
                    r[i] += matrix_madd(wy[k + pointr * n_i], a1, ws[k + pointr * n_i] * a2);
                }
                pointr = (pointr + 1) % m_i;
            }
        }
    }
}

// =====================================================================
// errclb
// =====================================================================

pub(crate) fn errclb(
    n: i32,
    m: i32,
    factr: f64,
    l: &[f64],
    u: &[f64],
    nbd: &[i32],
    task: &mut [c_char],
    info: &mut i32,
    k: &mut i32,
) {
    {
        if n <= 0 {
            cstrcpy(task, b"ERROR: N .LE. 0");
        }
        if m <= 0 {
            cstrcpy(task, b"ERROR: M .LE. 0");
        }
        if factr < 0.0 {
            cstrcpy(task, b"ERROR: FACTR .LT. 0");
        }
        for i in 0..n as usize {
            if nbd[i] < 0 || nbd[i] > 3 {
                cstrcpy(task, b"ERROR: INVALID NBD");
                *info = -6;
                *k = (i + 1) as i32;
            }
            if nbd[i] == 2 && l[i] > u[i] {
                cstrcpy(task, b"ERROR: NO FEASIBLE SOLUTION");
                *info = -7;
                *k = (i + 1) as i32;
            }
        }
    }
}

// =====================================================================
// formk
// =====================================================================

pub(crate) fn formk(
    n: i32,
    nsub: &mut i32,
    ind: &[i32],
    nenter: &i32,
    ileave: &i32,
    indx2: &[i32],
    iupdat: &i32,
    updatd: &i32,
    wn: &mut [f64],
    wn1: &mut [f64],
    m: i32,
    ws: &[f64],
    wy: &[f64],
    sy: &[f64],
    theta: &f64,
    col: &i32,
    head: &i32,
    info: &mut i32,
) {
    {
        let m2 = 2 * m;
        let m2i = m2 as usize;
        let mi = m as usize;
        let ni = n as usize;
        let upcl: i32;

        if *updatd != 0 {
            if *iupdat > m {
                for jy in 0..(m - 1) as usize {
                    let js = mi + jy;
                    let cnt = m - 1 - jy as i32;
                    dcopy_within(cnt, wn1, (jy + 1) + (jy + 1) * m2i, 1, jy + jy * m2i, 1);
                    dcopy_within(cnt, wn1, (js + 1) + (js + 1) * m2i, 1, js + js * m2i, 1);
                    dcopy_within(
                        m - 1,
                        wn1,
                        (m as usize + 1) + (jy + 1) * m2i,
                        1,
                        mi + jy * m2i,
                        1,
                    );
                }
            }
            let pbegin = 0;
            let pend = *nsub - 1;
            let dbegin = *nsub;
            let dend = n - 1;
            let iy = (*col - 1) as usize;
            let is_ = mi + (*col - 1) as usize;
            let mut ipntr = (*head + *col - 2) as usize;
            if ipntr >= mi {
                ipntr -= mi;
            }
            let mut jpntr = (*head - 1) as usize;
            for jy in 0..*col as usize {
                let js = mi + jy;
                let (mut t1, mut t2, mut t3) = (0.0_f64, 0.0_f64, 0.0_f64);
                for k in pbegin as usize..=pend as usize {
                    let k1 = (ind[k] - 1) as usize;
                    t1 = crate::blas_madd(wy[k1 + ipntr * ni], wy[k1 + jpntr * ni], t1);
                }
                for k in dbegin as usize..=dend as usize {
                    let k1 = (ind[k] - 1) as usize;
                    t2 = crate::blas_madd(ws[k1 + ipntr * ni], ws[k1 + jpntr * ni], t2);
                    t3 = crate::blas_madd(ws[k1 + ipntr * ni], wy[k1 + jpntr * ni], t3);
                }
                wn1[iy + jy * m2i] = t1;
                wn1[is_ + js * m2i] = t2;
                wn1[is_ + jy * m2i] = t3;
                jpntr = (jpntr + 1) % mi;
            }
            let jy = (*col - 1) as usize;
            let mut jpntr = (*head + *col - 2) as usize;
            if jpntr >= mi {
                jpntr -= mi;
            }
            let mut ipntr = (*head - 1) as usize;
            for i in 0..*col as usize {
                let is_ = mi + i;
                let mut t3 = 0.0_f64;
                for k in pbegin as usize..=pend as usize {
                    let k1 = (ind[k] - 1) as usize;
                    t3 = crate::blas_madd(ws[k1 + ipntr * ni], wy[k1 + jpntr * ni], t3);
                }
                ipntr = (ipntr + 1) % mi;
                wn1[is_ + jy * m2i] = t3;
            }
            upcl = *col - 1;
        } else {
            upcl = *col;
        }

        // modify blocks (1,1) and (2,2)
        let mut ipntr = (*head - 1) as usize;
        for iy in 0..upcl as usize {
            let is_ = mi + iy;
            let mut jpntr = (*head - 1) as usize;
            for jy in 0..=iy {
                let js = mi + jy;
                let (mut t1, mut t2, mut t3, mut t4) = (0.0, 0.0, 0.0, 0.0);
                for k in 0..*nenter as usize {
                    let k1 = (indx2[k] - 1) as usize;
                    t1 = crate::blas_madd(wy[k1 + ipntr * ni], wy[k1 + jpntr * ni], t1);
                    t2 = crate::blas_madd(ws[k1 + ipntr * ni], ws[k1 + jpntr * ni], t2);
                }
                for k in (*ileave - 1) as usize..ni {
                    let k1 = (indx2[k] - 1) as usize;
                    t3 = crate::blas_madd(wy[k1 + ipntr * ni], wy[k1 + jpntr * ni], t3);
                    t4 = crate::blas_madd(ws[k1 + ipntr * ni], ws[k1 + jpntr * ni], t4);
                }
                wn1[iy + jy * m2i] = wn1[iy + jy * m2i] + t1 - t3;
                wn1[is_ + js * m2i] = wn1[is_ + js * m2i] - t2 + t4;
                jpntr = (jpntr + 1) % mi;
            }
            ipntr = (ipntr + 1) % mi;
        }

        // modify block (2,1)
        let mut ipntr = (*head - 1) as usize;
        for is_ in mi..(mi + upcl as usize) {
            let mut jpntr = (*head - 1) as usize;
            for jy in 0..upcl as usize {
                let (mut t1, mut t3) = (0.0_f64, 0.0_f64);
                for k in 0..*nenter as usize {
                    let k1 = (indx2[k] - 1) as usize;
                    t1 = crate::blas_madd(ws[k1 + ipntr * ni], wy[k1 + jpntr * ni], t1);
                }
                for k in (*ileave - 1) as usize..ni {
                    let k1 = (indx2[k] - 1) as usize;
                    t3 = crate::blas_madd(ws[k1 + ipntr * ni], wy[k1 + jpntr * ni], t3);
                }
                if is_ <= jy + mi {
                    wn1[is_ + jy * m2i] += t1 - t3;
                } else {
                    wn1[is_ + jy * m2i] += -t1 + t3;
                }
                jpntr = (jpntr + 1) % mi;
            }
            ipntr = (ipntr + 1) % mi;
        }

        // Form upper triangle of WN
        for iy in 0..*col as usize {
            let is_ = *col as usize + iy;
            let is1 = mi + iy;
            for jy in 0..=iy {
                let js = *col as usize + jy;
                let js1 = mi + jy;
                wn[jy + iy * m2i] = wn1[iy + jy * m2i] / *theta;
                wn[js + is_ * m2i] = wn1[is1 + js1 * m2i] * *theta;
            }
            // (1,2) block of the upper triangle: -wn1 below the diagonal
            // of the block, +wn1 on and above it (Fortran wn(jy, is)).
            for jy in 0..iy {
                wn[jy + is_ * m2i] = -wn1[is1 + jy * m2i];
            }
            for jy in iy..*col as usize {
                wn[jy + is_ * m2i] = wn1[is1 + jy * m2i];
            }
            // sy diagonal enters the (1,1) block diagonal.
            wn[iy + iy * m2i] += sy[iy + iy * mi];
        }

        // Cholesky (1,1)
        *info = dpofa(wn, m2, *col);
        if *info != 0 {
            *info = -1;
            return;
        }

        // L^-1 in (1,2)
        let col2 = *col * 2;
        for js in *col..col2 {
            // GNU ignores intermediate dtrsl info codes here; the final
            // dpofa below decides success.
            // The solved column js >= col lies outside the col x col
            // triangle dtrsl reads, so solving a copy is identical.
            let at = js as usize * m2i;
            let mut column = wn[at..at + *col as usize].to_vec();
            *info = dtrsl(wn, m2, *col, &mut column, 11);
            wn[at..at + *col as usize].copy_from_slice(&column);
        }

        // Complete (2,2)
        for is_ in *col as usize..col2 as usize {
            for js in is_..col2 as usize {
                wn[is_ + js * m2i] += ddot(*col, &wn[is_ * m2i..], 1, &wn[js * m2i..], 1);
            }
        }

        // Cholesky (2,2)
        *info = dpofa(&mut wn[*col as usize + *col as usize * m2i..], m2, *col);
        if *info != 0 {
            *info = -2;
        }
    }
}

// =====================================================================
// formt
// =====================================================================

pub(crate) fn formt(
    m: i32,
    wt: &mut [f64],
    sy: &[f64],
    ss: &[f64],
    col: &i32,
    theta: &f64,
    info: &mut i32,
) {
    {
        let mi = m as usize;
        for j in 0..*col as usize {
            wt[j * mi] = *theta * ss[j * mi];
        }
        for i in 1..*col as usize {
            for j in i..*col as usize {
                // Fortran: k1 = min(i,j) - 1 (1-based) == 0-based loop
                // bound min(i,j) here since j >= i in this loop.
                let mut ddum = 0.0_f64;
                for k in 0..i {
                    ddum += sy[i + k * mi] * sy[j + k * mi] / sy[k + k * mi];
                }
                wt[i + j * mi] = matrix_madd(*theta, ss[i + j * mi], ddum);
            }
        }
        *info = dpofa(wt, m, *col);
        if *info != 0 {
            *info = -3;
        }
    }
}

// =====================================================================
// freev
// =====================================================================

pub(crate) fn freev(
    n: i32,
    nfree: &mut i32,
    indx: &mut [i32],
    nenter: &mut i32,
    ileave: &mut i32,
    indx2: &mut [i32],
    iwhere: &[i32],
    wrk: &mut i32,
    updatd: &i32,
    cnstnd: &i32,
    iprint: i32,
    iter: &i32,
) {
    {
        *nenter = 0;
        *ileave = n + 1;
        if *iter > 0 && *cnstnd != 0 {
            for i in 0..*nfree as usize {
                let k = indx[i];
                if iwhere[(k - 1) as usize] > 0 {
                    *ileave -= 1;
                    indx2[(*ileave - 1) as usize] = k;
                    if iprint >= 100 {
                        eprintln!("Variable {} leaves the set of free variables", k);
                    }
                }
            }
            for i in *nfree as usize..n as usize {
                let k = indx[i];
                if iwhere[(k - 1) as usize] <= 0 {
                    *nenter += 1;
                    indx2[(*nenter - 1) as usize] = k;
                    if iprint >= 100 {
                        eprintln!("Variable {} enters the set of free variables", k);
                    }
                }
                if iprint >= 100 {
                    eprintln!(
                        "{} variables leave; {} variables enter",
                        n + 1 - *ileave,
                        *nenter
                    );
                }
            }
        }
        *wrk = if *ileave < n + 1 || *nenter > 0 || *updatd != 0 {
            1
        } else {
            0
        };
        *nfree = 0;
        let mut iact = n + 1;
        for i in 0..n as usize {
            if iwhere[i] <= 0 {
                *nfree += 1;
                indx[(*nfree - 1) as usize] = (i + 1) as i32;
            } else {
                iact -= 1;
                indx[(iact - 1) as usize] = (i + 1) as i32;
            }
        }
        if iprint >= 99 {
            eprintln!(
                "{}  variables are free at GCP on iteration {}",
                *nfree,
                *iter + 1
            );
        }
    }
}

// =====================================================================
// hpsolb
// =====================================================================

fn hpsolb(n: i32, t: &mut [f64], iorder: &mut [i32], iheap: i32) {
    {
        // 0-based indexing
        if iheap == 0 {
            for k in 1..n as usize {
                let ddum = t[k];
                let indxin = iorder[k];
                let mut i = k;
                loop {
                    if i == 0 {
                        break;
                    }
                    let j = (i - 1) / 2;
                    if ddum < t[j] {
                        t[i] = t[j];
                        iorder[i] = iorder[j];
                        i = j;
                    } else {
                        break;
                    }
                }
                t[i] = ddum;
                iorder[i] = indxin;
            }
        }
        if n > 1 {
            let mut i = 0usize;
            let out = t[0];
            let indxou = iorder[0];
            let ddum = t[(n - 1) as usize];
            let indxin = iorder[(n - 1) as usize];
            loop {
                let mut j = i + i + 1;
                if j <= (n - 2) as usize {
                    if t[j + 1] < t[j] {
                        j += 1;
                    }
                    if t[j] < ddum {
                        t[i] = t[j];
                        iorder[i] = iorder[j];
                        i = j;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            t[i] = ddum;
            iorder[i] = indxin;
            t[(n - 1) as usize] = out;
            iorder[(n - 1) as usize] = indxou;
        }
    }
}

// =====================================================================
// lnsrlb
// =====================================================================

pub(crate) fn lnsrlb(
    n: i32,
    l: &[f64],
    u: &[f64],
    nbd: &[i32],
    x: &mut [f64],
    f: &mut f64,
    g: &mut [f64],
    d: &mut [f64],
    r: &mut [f64],
    t: &mut [f64],
    z: &[f64],
    task: &mut [c_char],
    csave: &mut [c_char],
    st: &mut LbfgsbState,
) {
    {
        const STPMIN: f64 = 0.0;
        const FTOL: f64 = 0.001;
        const GTOL: f64 = 0.9;
        const XTOL: f64 = 0.1;

        if cstrncmp(task, b"FG_LN", 5) {
            // goto L556
        } else {
            st.dtd = ddot(n, d, 1, d, 1);
            st.dnorm = sqrt(st.dtd);
            st.stpmx = 1e10;
            if st.cnstnd != 0 {
                if st.iter == 0 {
                    st.stpmx = 1.0;
                } else {
                    for i in 0..n as usize {
                        let a1 = d[i];
                        if nbd[i] != 0 {
                            if a1 < 0.0 && nbd[i] <= 2 {
                                let a2 = l[i] - x[i];
                                if a2 >= 0.0 {
                                    st.stpmx = 0.0;
                                } else if a1 * st.stpmx < a2 {
                                    st.stpmx = a2 / a1;
                                }
                            } else if a1 > 0.0 && nbd[i] >= 2 {
                                let a2 = u[i] - x[i];
                                if a2 <= 0.0 {
                                    st.stpmx = 0.0;
                                } else if a1 * st.stpmx > a2 {
                                    st.stpmx = a2 / a1;
                                }
                            }
                        }
                    }
                }
            }
            if st.iter == 0 && st.boxed == 0 {
                let d1 = 1.0 / st.dnorm;
                st.stp = d1.min(st.stpmx);
            } else {
                st.stp = 1.0;
            }
            dcopy(n, x, 1, t, 1);
            dcopy(n, g, 1, r, 1);
            st.fold = *f;
            st.ifun = 0;
            st.iback = 0;
            cstrcpy(csave, b"START");
        }

        // L556
        st.gd = ddot(n, g, 1, d, 1);
        if st.ifun == 0 {
            st.gdold = st.gd;
            if st.gd >= 0.0 {
                st.info = -4;
                return;
            }
        }
        // dcsrch keeps its own state in the dcsrch_* fields; gd and stp are
        // passed by reference exactly as the C statics were.
        let (mut gd, mut stp) = (st.gd, st.stp);
        dcsrch(
            f, &mut gd, &mut stp, FTOL, GTOL, XTOL, STPMIN, st.stpmx, csave, st,
        );
        (st.gd, st.stp) = (gd, stp);
        st.xstep = st.stp * st.dnorm;
        if !cstrncmp(csave, b"CONV", 4) && !cstrncmp(csave, b"WARN", 4) {
            cstrcpy(task, b"FG_LNSRCH");
            st.ifun += 1;
            st.nfgv += 1;
            st.iback = st.ifun - 1;
            if st.stp == 1.0 {
                dcopy(n, z, 1, x, 1);
            } else {
                for i in 0..n as usize {
                    x[i] = crate::blas_madd(st.stp, d[i], t[i]);
                }
            }
        } else {
            cstrcpy(task, b"NEW_X");
        }
    }
}

// =====================================================================
// matupd
// =====================================================================

pub(crate) fn matupd(
    n: i32,
    m: i32,
    ws: &mut [f64],
    wy: &mut [f64],
    sy: &mut [f64],
    ss: &mut [f64],
    d: &[f64],
    r: &[f64],
    itail: &mut i32,
    iupdat: &i32,
    col: &mut i32,
    head: &mut i32,
    theta: &mut f64,
    rr: &f64,
    dr: &f64,
    stp: &f64,
    dtd: &f64,
) {
    {
        let mi = m as usize;
        let ni = n as usize;
        if *iupdat <= m {
            *col = *iupdat;
            *itail = (*head + *iupdat - 2) % m + 1;
        } else {
            *itail = *itail % m + 1;
            *head = *head % m + 1;
        }
        // itail and head are 1-based; convert to 0-based for array access
        dcopy(n, d, 1, &mut ws[(*itail - 1) as usize * ni..], 1);
        dcopy(n, r, 1, &mut wy[(*itail - 1) as usize * ni..], 1);
        *theta = *rr / *dr;

        if *iupdat > m {
            // Move old information: Fortran dcopy(j, ss(2, j+1), ss(1, j))
            // and dcopy(col-j, sy(j+1, j+1), sy(j, j)) with 0-based j here.
            for j in 0..(*col - 1) as usize {
                dcopy_within(j as i32 + 1, ss, 1 + (j + 1) * mi, 1, j * mi, 1);
                let cnt = *col - (j as i32 + 1);
                dcopy_within(cnt, sy, (j + 1) + (j + 1) * mi, 1, j + j * mi, 1);
            }
        }

        // Add new information: the last row of SY and the last column of SS.
        // Fortran indices col_f/j_f are 1-based; raw offsets are 0-based.
        let col0 = (*col - 1) as usize;
        let mut pointr = (*head - 1) as usize;
        for j in 0..col0 {
            sy[col0 + j * mi] = ddot(n, d, 1, &wy[pointr * ni..], 1);
            ss[j + col0 * mi] = ddot(n, &ws[pointr * ni..], 1, d, 1);
            pointr = (pointr + 1) % mi;
        }
        if *stp == 1.0 {
            ss[col0 + col0 * mi] = *dtd;
        } else {
            ss[col0 + col0 * mi] = *stp * *stp * *dtd;
        }
        sy[col0 + col0 * mi] = *dr;
    }
}

// =====================================================================
// projgr
// =====================================================================

pub(crate) fn projgr(
    n: i32,
    l: &[f64],
    u: &[f64],
    nbd: &[i32],
    x: &[f64],
    g: &[f64],
    sbgnrm: &mut f64,
) {
    {
        // Note: C code uses 0-based here already!
        *sbgnrm = 0.0;
        for i in 0..n as usize {
            let mut gi = g[i];
            if nbd[i] != 0 {
                if gi < 0.0 {
                    if nbd[i] >= 2 {
                        let d1 = x[i] - u[i];
                        if gi < d1 {
                            gi = d1;
                        }
                    }
                } else {
                    if nbd[i] <= 2 {
                        let d1 = x[i] - l[i];
                        if gi > d1 {
                            gi = d1;
                        }
                    }
                }
            }
            let abs_gi = fabs(gi);
            if *sbgnrm < abs_gi {
                *sbgnrm = abs_gi;
            }
        }
    }
}

// =====================================================================
// subsm
// =====================================================================

pub(crate) fn subsm(
    n: i32,
    m: i32,
    nsub: &i32,
    ind: &[i32],
    l: &[f64],
    u: &[f64],
    nbd: &[i32],
    x: &mut [f64],
    d: &mut [f64],
    ws: &[f64],
    wy: &[f64],
    theta: &f64,
    col: &i32,
    head: &i32,
    iword: &mut i32,
    wv: &mut [f64],
    wn: &[f64],
    // GNU's subsm never reads iprint either — the parameter rides the
    // Fortran signature without a printing site in the body.
    _iprint: i32,
    info: &mut i32,
) {
    {
        let m2 = 2 * m;
        let mi = m as usize;
        let ni = n as usize;
        let col2 = *col * 2;
        let ns = *nsub;
        if ns <= 0 {
            return;
        }

        let mut pointr = (*head - 1) as usize;
        for i in 0..*col as usize {
            let (mut t1, mut t2) = (0.0_f64, 0.0_f64);
            for j in 0..ns as usize {
                let k = (ind[j] - 1) as usize;
                t1 = crate::blas_madd(wy[k + pointr * ni], d[j], t1);
                t2 = crate::blas_madd(ws[k + pointr * ni], d[j], t2);
            }
            wv[i] = t1;
            wv[*col as usize + i] = *theta * t2;
            pointr = (pointr + 1) % mi;
        }

        *info = dtrsl(wn, m2, col2, wv, 11);
        if *info != 0 {
            return;
        }
        for i in 0..*col as usize {
            wv[i] = -wv[i];
        }
        *info = dtrsl(wn, m2, col2, wv, 1);
        if *info != 0 {
            return;
        }

        let mut pointr = (*head - 1) as usize;
        for jy in 0..*col as usize {
            let js = *col as usize + jy;
            for i in 0..ns as usize {
                let k = (ind[i] - 1) as usize;
                d[i] += crate::blas_madd(
                    ws[k + pointr * ni],
                    wv[js],
                    wy[k + pointr * ni] * wv[jy] / *theta,
                );
            }
            pointr = (pointr + 1) % mi;
        }
        for i in 0..ns as usize {
            d[i] /= *theta;
        }

        // Backtrack to feasible region
        let mut alpha = 1.0_f64;
        let mut temp1 = alpha;
        let mut ibd = 0i32;
        for i in 0..ns as usize {
            let k = (ind[i] - 1) as usize;
            let dk = d[i];
            if nbd[k] != 0 {
                if dk < 0.0 && nbd[k] <= 2 {
                    let temp2 = l[k] - x[k];
                    if temp2 >= 0.0 {
                        temp1 = 0.0;
                    } else if dk * alpha < temp2 {
                        temp1 = temp2 / dk;
                    }
                } else if dk > 0.0 && nbd[k] >= 2 {
                    let temp2 = u[k] - x[k];
                    if temp2 <= 0.0 {
                        temp1 = 0.0;
                    } else if dk * alpha > temp2 {
                        temp1 = temp2 / dk;
                    }
                }
                if temp1 < alpha {
                    alpha = temp1;
                    ibd = i as i32 + 1; // 1-based
                }
            }
        }
        if alpha < 1.0 {
            let dk = d[(ibd - 1) as usize];
            let k = (ind[(ibd - 1) as usize] - 1) as usize;
            if dk > 0.0 {
                x[k] = u[k];
                d[(ibd - 1) as usize] = 0.0;
            } else if dk < 0.0 {
                x[k] = l[k];
                d[(ibd - 1) as usize] = 0.0;
            }
        }
        for i in 0..ns as usize {
            let k = (ind[i] - 1) as usize;
            x[k] = matrix_madd(alpha, d[i], x[k]);
        }
        *iword = if alpha < 1.0 { 1 } else { 0 };
    }
}

// =====================================================================
// dcsrch
// =====================================================================

fn dcsrch(
    f: &mut f64,
    g: &mut f64,
    stp: &mut f64,
    ftol: f64,
    gtol: f64,
    xtol: f64,
    stpmin: f64,
    stpmax: f64,
    task: &mut [c_char],
    st: &mut LbfgsbState,
) {
    {
        let ftest: f64;
        let mut fm: f64;
        let mut gm: f64;
        let mut fxm: f64;
        let mut fym: f64;
        let mut gxm: f64;
        let mut gym: f64;

        if cstrncmp(task, b"START", 5) {
            if *stp < stpmin {
                cstrcpy(task, b"ERROR: STP .LT. STPMIN");
            }
            if *stp > stpmax {
                cstrcpy(task, b"ERROR: STP .GT. STPMAX");
            }
            if *g >= 0.0 {
                cstrcpy(task, b"ERROR: INITIAL G .GE. ZERO");
            }
            if ftol < 0.0 {
                cstrcpy(task, b"ERROR: FTOL .LT. ZERO");
            }
            if gtol < 0.0 {
                cstrcpy(task, b"ERROR: GTOL .LT. ZERO");
            }
            if xtol < 0.0 {
                cstrcpy(task, b"ERROR: XTOL .LT. ZERO");
            }
            if stpmin < 0.0 {
                cstrcpy(task, b"ERROR: STPMIN .LT. ZERO");
            }
            if stpmax < stpmin {
                cstrcpy(task, b"ERROR: STPMAX .LT. STPMIN");
            }
            if cstrncmp(task, b"ERROR", 5) {
                return;
            }

            st.dcsrch_brackt = 0;
            st.dcsrch_stage = 1;
            st.dcsrch_finit = *f;
            st.dcsrch_ginit = *g;
            st.dcsrch_gtest = ftol * st.dcsrch_ginit;
            st.dcsrch_width = stpmax - stpmin;
            st.dcsrch_width1 = st.dcsrch_width / 0.5;
            st.dcsrch_stx = 0.0;
            st.dcsrch_fx = st.dcsrch_finit;
            st.dcsrch_gx = st.dcsrch_ginit;
            st.dcsrch_sty = 0.0;
            st.dcsrch_fy = st.dcsrch_finit;
            st.dcsrch_gy = st.dcsrch_ginit;
            st.dcsrch_stmin = 0.0;
            st.dcsrch_stmax = *stp + *stp * 4.0;
            cstrcpy(task, b"FG");
            return;
        }

        ftest = st.dcsrch_finit + *stp * st.dcsrch_gtest;
        if st.dcsrch_stage == 1 && *f <= ftest && *g >= 0.0 {
            st.dcsrch_stage = 2;
        }

        if st.dcsrch_brackt != 0 && (*stp <= st.dcsrch_stmin || *stp >= st.dcsrch_stmax) {
            cstrcpy(task, b"WARNING: ROUNDING ERRORS PREVENT PROGRESS");
        }
        if st.dcsrch_brackt != 0 && st.dcsrch_stmax - st.dcsrch_stmin <= xtol * st.dcsrch_stmax {
            cstrcpy(task, b"WARNING: XTOL TEST SATISFIED");
        }
        if *stp == stpmax && *f <= ftest && *g <= st.dcsrch_gtest {
            cstrcpy(task, b"WARNING: STP = STPMAX");
        }
        if *stp == stpmin && (*f > ftest || *g >= st.dcsrch_gtest) {
            cstrcpy(task, b"WARNING: STP = STPMIN");
        }
        if *f <= ftest && fabs(*g) <= gtol * (-st.dcsrch_ginit) {
            cstrcpy(task, b"CONVERGENCE");
        }
        if cstrncmp(task, b"WARN", 4) || cstrncmp(task, b"CONV", 4) {
            return;
        }

        if st.dcsrch_stage == 1 && *f <= st.dcsrch_fx && *f > ftest {
            fm = *f - *stp * st.dcsrch_gtest;
            fxm = st.dcsrch_fx - st.dcsrch_stx * st.dcsrch_gtest;
            fym = st.dcsrch_fy - st.dcsrch_sty * st.dcsrch_gtest;
            gm = *g - st.dcsrch_gtest;
            gxm = st.dcsrch_gx - st.dcsrch_gtest;
            gym = st.dcsrch_gy - st.dcsrch_gtest;
            dcstep(
                &mut st.dcsrch_stx,
                &mut fxm,
                &mut gxm,
                &mut st.dcsrch_sty,
                &mut fym,
                &mut gym,
                stp,
                &mut fm,
                &mut gm,
                &mut st.dcsrch_brackt,
                &mut st.dcsrch_stmin,
                &mut st.dcsrch_stmax,
            );
            st.dcsrch_fx = fxm + st.dcsrch_stx * st.dcsrch_gtest;
            st.dcsrch_fy = fym + st.dcsrch_sty * st.dcsrch_gtest;
            st.dcsrch_gx = gxm + st.dcsrch_gtest;
            st.dcsrch_gy = gym + st.dcsrch_gtest;
        } else {
            dcstep(
                &mut st.dcsrch_stx,
                &mut st.dcsrch_fx,
                &mut st.dcsrch_gx,
                &mut st.dcsrch_sty,
                &mut st.dcsrch_fy,
                &mut st.dcsrch_gy,
                stp,
                f,
                g,
                &mut st.dcsrch_brackt,
                &mut st.dcsrch_stmin,
                &mut st.dcsrch_stmax,
            );
        }

        if st.dcsrch_brackt != 0 {
            if fabs(st.dcsrch_sty - st.dcsrch_stx) >= st.dcsrch_width1 * 0.66 {
                *stp = st.dcsrch_stx + (st.dcsrch_sty - st.dcsrch_stx) * 0.5;
            }
            st.dcsrch_width1 = st.dcsrch_width;
            st.dcsrch_width = fabs(st.dcsrch_sty - st.dcsrch_stx);
        }

        if st.dcsrch_brackt != 0 {
            st.dcsrch_stmin = st.dcsrch_stx.min(st.dcsrch_sty);
            st.dcsrch_stmax = st.dcsrch_stx.max(st.dcsrch_sty);
        } else {
            st.dcsrch_stmin = *stp + (*stp - st.dcsrch_stx) * 1.1;
            st.dcsrch_stmax = *stp + (*stp - st.dcsrch_stx) * 4.0;
        }
        if *stp < stpmin {
            *stp = stpmin;
        }
        if *stp > stpmax {
            *stp = stpmax;
        }

        if (st.dcsrch_brackt != 0 && (*stp <= st.dcsrch_stmin || *stp >= st.dcsrch_stmax))
            || (st.dcsrch_brackt != 0
                && (st.dcsrch_stmax - st.dcsrch_stmin <= xtol * st.dcsrch_stmax))
        {
            *stp = st.dcsrch_stx;
        }
        cstrcpy(task, b"FG");
    }
}

// =====================================================================
// dcstep
// =====================================================================

fn dcstep(
    stx: &mut f64,
    fx: &mut f64,
    dx: &mut f64,
    sty: &mut f64,
    fy: &mut f64,
    dy: &mut f64,
    stp: &mut f64,
    fp: &mut f64,
    dp: &mut f64,
    brackt: &mut i32,
    stpmin: &mut f64,
    stpmax: &mut f64,
) {
    {
        let sgnd = *dp * (*dx / fabs(*dx));
        let theta: f64;
        let s: f64;
        let mut gamm: f64;
        let p: f64;
        let q: f64;
        let r__: f64;
        let stpc: f64;
        let mut stpf: f64;
        let stpq: f64;

        if *fp > *fx {
            theta = (*fx - *fp) * 3.0 / (*stp - *stx) + *dx + *dp;
            s = fabs(theta).max(fabs(*dx)).max(fabs(*dp));
            gamm = s * sqrt((theta / s).powi(2) - *dx / s * (*dp / s));
            if *stp < *stx {
                gamm = -gamm;
            }
            p = gamm - *dx + theta;
            q = gamm - *dx + gamm + *dp;
            r__ = p / q;
            stpc = *stx + r__ * (*stp - *stx);
            stpq = *stx + *dx / ((*fx - *fp) / (*stp - *stx) + *dx) / 2.0 * (*stp - *stx);
            stpf = if fabs(stpc - *stx) < fabs(stpq - *stx) {
                stpc
            } else {
                stpc + (stpq - stpc) / 2.0
            };
            *brackt = 1;
        } else if sgnd < 0.0 {
            theta = (*fx - *fp) * 3.0 / (*stp - *stx) + *dx + *dp;
            s = fabs(theta).max(fabs(*dx)).max(fabs(*dp));
            gamm = s * sqrt((theta / s).powi(2) - *dx / s * (*dp / s));
            if *stp > *stx {
                gamm = -gamm;
            }
            p = gamm - *dp + theta;
            q = gamm - *dp + gamm + *dx;
            r__ = p / q;
            stpc = *stp + r__ * (*stx - *stp);
            stpq = *stp + *dp / (*dp - *dx) * (*stx - *stp);
            stpf = if fabs(stpc - *stp) > fabs(stpq - *stp) {
                stpc
            } else {
                stpq
            };
            *brackt = 1;
        } else if fabs(*dp) < fabs(*dx) {
            theta = (*fx - *fp) * 3.0 / (*stp - *stx) + *dx + *dp;
            s = fabs(theta).max(fabs(*dx)).max(fabs(*dp));
            let d1 = (theta / s).powi(2) - *dx / s * (*dp / s);
            gamm = if d1 < 0.0 { 0.0 } else { s * sqrt(d1) };
            if *stp > *stx {
                gamm = -gamm;
            }
            p = gamm - *dp + theta;
            q = gamm + (*dx - *dp) + gamm;
            r__ = p / q;
            if r__ < 0.0 && gamm != 0.0 {
                stpc = *stp + r__ * (*stx - *stp);
            } else if *stp > *stx {
                stpc = *stpmax;
            } else {
                stpc = *stpmin;
            }
            stpq = *stp + *dp / (*dp - *dx) * (*stx - *stp);
            if *brackt != 0 {
                stpf = if fabs(stpc - *stp) < fabs(stpq - *stp) {
                    stpc
                } else {
                    stpq
                };
                let d1 = *stp + (*sty - *stp) * 0.66;
                stpf = if *stp > *stx {
                    d1.min(stpf)
                } else {
                    d1.max(stpf)
                };
            } else {
                stpf = if fabs(stpc - *stp) > fabs(stpq - *stp) {
                    stpc
                } else {
                    stpq
                };
                stpf = (*stpmax).min(stpf);
                stpf = (*stpmin).max(stpf);
            }
        } else {
            if *brackt != 0 {
                theta = (*fp - *fy) * 3.0 / (*sty - *stp) + *dy + *dp;
                s = fabs(theta).max(fabs(*dy)).max(fabs(*dp));
                gamm = s * sqrt((theta / s).powi(2) - *dy / s * (*dp / s));
                if *stp > *sty {
                    gamm = -gamm;
                }
                p = gamm - *dp + theta;
                q = gamm - *dp + gamm + *dy;
                r__ = p / q;
                stpc = *stp + r__ * (*sty - *stp);
                stpf = stpc;
            } else if *stp > *stx {
                stpf = *stpmax;
            } else {
                stpf = *stpmin;
            }
        }

        // Update interval
        if *fp > *fx {
            *sty = *stp;
            *fy = *fp;
            *dy = *dp;
        } else {
            if sgnd < 0.0 {
                *sty = *stx;
                *fy = *fx;
                *dy = *dx;
            }
            *stx = *stp;
            *fx = *fp;
            *dx = *dp;
        }
        *stp = stpf;
    }
}

// =====================================================================
// Print routines
// =====================================================================

fn pvector(title: &[u8], x: &[f64], n: i32) {
    {
        let title_str = String::from_utf8_lossy(title);
        eprint!("{} ", title_str);
        for i in 0..n as usize {
            eprint!("{} ", x[i]);
        }
        eprintln!();
    }
}

pub(crate) fn prn1lb(n: i32, m: i32, l: &[f64], u: &[f64], x: &[f64], iprint: i32, epsmch: f64) {
    {
        if iprint >= 0 {
            eprintln!("N = {}, M = {} machine precision = {}", n, m, epsmch);
            if iprint >= 100 {
                pvector(b"L =", l, n);
                pvector(b"X0 =", x, n);
                pvector(b"U =", u, n);
            }
        }
    }
}

pub(crate) fn prn2lb(
    n: i32,
    x: &[f64],
    f: &f64,
    g: &[f64],
    iprint: i32,
    iter: i32,
    // The trailing parameters ride the Fortran signature exactly as GNU's
    // prn2lb carries them — the original's body prints none of them.
    _nfgv: i32,
    _nact: i32,
    sbgnrm: f64,
    _nint: i32,
    _word: &[u8],
    _iword: i32,
    iback: i32,
    _stp: f64,
    xstep: f64,
) {
    {
        if iprint >= 99 {
            eprintln!("LINE SEARCH {} times; norm of step = {}", iback, xstep);
            if iprint > 100 {
                pvector(b"X =", x, n);
                pvector(b"G =", g, n);
            }
        } else if iprint > 0 && iter % iprint == 0 {
            eprintln!(
                "At iterate {:5}  f = {:12.5e}  |proj g|=  {:12.5e}",
                iter, *f, sbgnrm
            );
        }
    }
}

pub(crate) fn prn3lb(
    n: i32,
    x: &[f64],
    f: &f64,
    task: &[c_char],
    iprint: i32,
    info: i32,
    iter: i32,
    nfgv: i32,
    nintol: i32,
    nskip: i32,
    nact: i32,
    sbgnrm: f64,
    // nint/word/iback/stp/xstep ride the Fortran signature exactly as
    // GNU's prn3lb carries them — the original's body prints none of them.
    _nint: i32,
    _word: &[u8],
    _iback: i32,
    _stp: f64,
    _xstep: f64,
    k: i32,
) {
    {
        if cstrncmp(task, b"CONV", 4) {
            if iprint >= 0 {
                eprintln!(
                    "\niterations {}\nfunction evaluations {}\nsegments explored during Cauchy searches {}\nBFGS updates skipped {}\nactive bounds at final generalized Cauchy point {}\nnorm of the final projected gradient {}\nfinal function value {}\n\n",
                    iter, nfgv, nintol, nskip, nact, sbgnrm, *f
                );
            }
            if iprint >= 100 {
                pvector(b"X =", x, n);
            }
            if iprint >= 1 {
                eprintln!("F = {}", *f);
            }
        }
        if iprint >= 0 {
            match info {
                -1 => eprintln!("Matrix in 1st Cholesky factorization in formk is not Pos. Def."),
                -2 => eprintln!("Matrix in 2st Cholesky factorization in formk is not Pos. Def."),
                -3 => eprintln!("Matrix in the Cholesky factorization in formt is not Pos. Def."),
                -4 => eprintln!("Derivative >= 0, backtracking line search impossible."),
                -5 => eprintln!(
                    "Warning:  more than 10 function and gradient evaluations\n   in the last line search"
                ),
                -6 => eprintln!("Input nbd({}) is invalid", k),
                -7 => eprintln!("l({}) > u({}).  No feasible solution", k, k),
                -8 => eprintln!("The triangular system is singular."),
                -9 => eprintln!(
                    "Line search cannot locate an adequate point after 20 function\nand gradient evaluations"
                ),
                _ => {}
            }
        }
    }
}
