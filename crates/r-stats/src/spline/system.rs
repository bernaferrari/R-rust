//! Ported Fortran routines (`sgram`, `stxwx`, `sslvrg`).

use std::os::raw::c_int;

use super::SplineArithmetic;
use super::banded::{dpbfa, dpbsl, sinerp};
use super::basis::{bsplvd, bvalue};
use super::interval::{findInterval, findInterval2};

/// sgram - compute the Gram matrix SIGMA of B-spline second derivatives.
/// SIGMA[i,j] := Int B''(i,t) B''(j,t) dt
///
/// Output diagonals: sg0 (main), sg1 (super-1), sg2 (super-2), sg3 (super-3)
///
/// Ported from R's Fortran sgram.f.
/// All arrays use 1-based Fortran indexing internally.
#[inline(always)]
fn sgram_contrib(
    width: f64,
    left_start: f64,
    left_delta: f64,
    right_start: f64,
    right_delta: f64,
    acc: f64,
) -> f64 {
    let cross = right_start.spline_madd(left_delta, right_delta * left_start);
    let base = right_start.spline_madd(left_start, 0.5 * cross);
    width.spline_madd((right_delta * left_delta).spline_madd(0.3330, base), acc)
}

pub(super) fn sgram(
    sg0: &mut [f64],
    sg1: &mut [f64],
    sg2: &mut [f64],
    sg3: &mut [f64],
    knot: &[f64],
    nk: &c_int,
) {
    {
        let nk = *nk as usize;
        let lentb = nk + 4;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 12]; // 4 x 3, column-major
        let mut yw1 = [0.0f64; 4];
        let mut yw2 = [0.0f64; 4];

        // Initialize sigma vectors
        for i in 0..nk {
            sg0[i] = 0.0;
            sg1[i] = 0.0;
            sg2[i] = 0.0;
            sg3[i] = 0.0;
        }

        let mut ileft: c_int = 0;

        for i in 1..=nk {
            let (raw, _mflag) =
                findInterval2(&knot[..nk + 1], knot[i - 1], false, false, false, ileft);
            ileft = raw;
            let left = raw + 1;

            // Left end second derivatives: bsplvd(knot, lentb, 4, tb(i), ileft, work, vnikx, 3)
            // vnikx(4,3) column-major: vnikx[(row-1) + (col-1)*4]
            bsplvd(
                &knot[..lentb],
                4,
                knot[i - 1],
                left,
                &mut work,
                &mut vnikx,
                3,
            );
            for ii in 0..4 {
                yw1[ii] = vnikx[ii + 2 * 4]; // vnikx(ii, 3)
            }

            // Right end second derivatives
            bsplvd(&knot[..lentb], 4, knot[i], left, &mut work, &mut vnikx, 3);
            for ii in 0..4 {
                yw2[ii] = vnikx[ii + 2 * 4] - yw1[ii]; // slope * interval length
            }

            let wpt = knot[i] - knot[i - 1];
            let ileft_u = left as usize;

            if ileft_u >= 4 {
                for ii in 0..4 {
                    let jj = ii;
                    let idx = ileft_u - 4 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                    if jj + 2 <= 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg2[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 2],
                                yw2[jj + 2],
                                sg2[idx],
                            );
                        }
                    }
                    if jj + 3 <= 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg3[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 3],
                                yw2[jj + 3],
                                sg3[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 3 {
                for ii in 0..3 {
                    let jj = ii;
                    let idx = ileft_u - 3 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 2 {
                        let idx = ileft_u - 3 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                    if jj + 2 <= 2 {
                        let idx = ileft_u - 3 + ii;
                        if idx < nk {
                            sg2[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 2],
                                yw2[jj + 2],
                                sg2[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 2 {
                for ii in 0..2 {
                    let jj = ii;
                    let idx = ileft_u - 2 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 1 {
                        let idx = ileft_u - 2 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 1 {
                let idx = 0;
                sg0[idx] = sgram_contrib(wpt, yw1[0], yw2[0], yw1[0], yw2[0], sg0[idx]);
            }
        }
    }
}

/// stxwx - compute X'WX and X'Wz matrices.
///
/// Outputs: xwy (X'Wy), hs0-hs3 (diagonals of X'WX)
///
/// Ported from R's Fortran stxwx.f.
/// All arrays use 1-based Fortran indexing internally.
pub(super) fn stxwx(
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    xwy: &mut [f64],
    hs0: &mut [f64],
    hs1: &mut [f64],
    hs2: &mut [f64],
    hs3: &mut [f64],
) {
    {
        let n = *n as usize;
        let nk = *nk as usize;
        let lenxk = nk + 4;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 4]; // 4 x 1
        let eps = 1e-9;

        // Initialize output vectors
        for i in 0..nk {
            xwy[i] = 0.0;
            hs0[i] = 0.0;
            hs1[i] = 0.0;
            hs2[i] = 0.0;
            hs3[i] = 0.0;
        }

        let ileft: c_int = 1; // 1-based

        for i in 0..n {
            // Find interval
            let (ret, mflag) = findInterval(&knot[..nk + 1], xs[i], false, false, ileft);
            // findInterval returns the 0-based interval index; for the right
            // boundary (mflag == 1) it returns n = nk+1, which already equals
            // Fortran interv's 1-based marker value, so no +1 shift there.
            let mut ileft = if mflag == 1 {
                (nk + 1) as c_int
            } else {
                ret + 1
            };

            if mflag == 1 {
                if xs[i] <= knot[nk] + eps {
                    ileft -= 1;
                } else {
                    return;
                }
            }

            // Evaluate B-splines at x(i)
            bsplvd(&knot[..lenxk], 4, xs[i], ileft, &mut work, &mut vnikx, 1);

            let j_base = ileft as usize - 4; // 0-based index into output arrays
            let w2 = ws[i] * ws[i];

            // Accumulate contributions from the 4 B-splines
            for b in 0..4 {
                let j = j_base + b; // 0-based column index
                if j >= nk {
                    break;
                }
                let v = vnikx[b]; // vnikx(b+1, 1) = B-spline value
                xwy[j] = (w2 * ys[i]).spline_madd(v, xwy[j]);
                hs0[j] = w2.spline_madd(v * v, hs0[j]);
                for bb in (b + 1)..4 {
                    let jb = j_base + bb;
                    if jb >= nk {
                        break;
                    }
                    let vb = vnikx[bb];
                    match bb - b {
                        1 => {
                            hs1[j] = (w2 * v).spline_madd(vb, hs1[j]);
                        }
                        2 => {
                            hs2[j] = (w2 * v).spline_madd(vb, hs2[j]);
                        }
                        3 => {
                            hs3[j] = (w2 * v).spline_madd(vb, hs3[j]);
                        }
                        _ => {} // intentionally unhandled: derivative order not requested
                    }
                }
            }
        }
    }
}

/// sslvrg - solve the penalized least squares problem for the spline.
///
/// Solves [X'WX + lambda*SIGMA] coef = X'Wy  and computes
/// smoothed values, leverages, and cross-validation criterion.
///
/// Ported from R's Fortran sslvrg.f.
/// All arrays use 1-based Fortran indexing internally.
pub(super) fn sslvrg(
    penalt: &f64,
    dofoff: &f64,
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    ssw: &f64,
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    coef: &mut [f64],
    sz: &mut [f64],
    lev: &mut [f64],
    crit: &mut f64,
    icrit: &c_int,
    lambda: &f64,
    xwy: &[f64],
    hs0: &[f64],
    hs1: &[f64],
    hs2: &[f64],
    hs3: &[f64],
    sg0: &[f64],
    sg1: &[f64],
    sg2: &[f64],
    sg3: &[f64],
    abd: &mut [f64],
    p1ip: &mut [f64],
    p2ip: &mut [f64],
    ld4: &c_int,
    ldnk: &c_int,
    info: &mut c_int,
) {
    {
        let n = *n as usize;
        let nk = *nk as usize;
        let ld4 = *ld4 as usize;
        let ldnk = *ldnk as usize;
        let lenkno = nk + 4;
        let eps = 1e-11;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 4]; // 4 x 1
        let mut ileft: c_int = 1;

        // Compute coefficients: coef = xwy, abd diagonal = hs + lambda*sg
        for i in 0..nk {
            coef[i] = xwy[i];
            // abd(4, j) = hs0(j) + lambda * sg0(j)  [1-based: row 4 = 0-based row 3]
            abd[3 + i * ld4] = lambda.spline_madd(sg0[i], hs0[i]);
        }
        for i in 0..(nk - 1) {
            // abd(3, j+1) = hs1(j) + lambda * sg1(j)  [0-based row 2]
            abd[2 + (i + 1) * ld4] = lambda.spline_madd(sg1[i], hs1[i]);
        }
        for i in 0..(nk - 2) {
            // abd(2, j+2) = hs2(j) + lambda * sg2(j)  [0-based row 1]
            abd[1 + (i + 2) * ld4] = lambda.spline_madd(sg2[i], hs2[i]);
        }
        for i in 0..(nk - 3) {
            // abd(1, j+3) = hs3(j) + lambda * sg3(j)  [0-based row 0]
            abd[0 + (i + 3) * ld4] = lambda.spline_madd(sg3[i], hs3[i]);
        }

        // Factorize banded matrix abd
        let info_val: c_int = dpbfa(&mut abd[..ld4 * nk], ld4 as c_int, nk as c_int, 3);
        if info_val != 0 {
            *info = info_val;
            return;
        }

        // Solve linear system
        dpbsl(
            &abd[..ld4 * nk],
            ld4 as c_int,
            nk as c_int,
            3,
            &mut coef[..nk],
        );

        // Value of smooth at data points
        for i in 0..n {
            let xv = xs[i];
            sz[i] = bvalue(&knot[..nk + 4], &coef[..nk], 4, xv, 0);
        }

        // Compute criterion if requested
        if *icrit >= 1 {
            // Get leverages
            sinerp(
                &abd[..ld4 * nk],
                ld4 as c_int,
                nk as c_int,
                &mut p1ip[..ld4 * nk],
                &mut p2ip[..ldnk * nk],
                ldnk as c_int,
                0,
            );

            for i in 0..n {
                let mut xv = xs[i];
                let (i_ret, mflag) = findInterval(&knot[..nk + 1], xv, false, false, ileft);
                ileft = i_ret;
                ileft += 1; // convert to 1-based

                if mflag == -1 {
                    ileft = 4;
                    xv = knot[3] + eps;
                } else if mflag == 1 {
                    ileft = nk as c_int;
                    xv = knot[nk] - eps;
                }

                let j = ileft as usize - 4;

                bsplvd(&knot[..lenkno], 4, xv, ileft, &mut work, &mut vnikx, 1);
                let b0 = vnikx[0];
                let b1 = vnikx[1];
                let b2 = vnikx[2];
                let b3 = vnikx[3];

                // p1ip uses column-major: p1ip(row-1, col-1) = p1ip[(row-1) + (col-1)*ld4]
                let p40 = p1ip[3 + j * ld4];
                let p30 = p1ip[2 + j * ld4];
                let p20 = p1ip[1 + j * ld4];
                let p10 = p1ip[0 + j * ld4];
                let p41 = p1ip[3 + (j + 1) * ld4];
                let p31 = p1ip[2 + (j + 1) * ld4];
                let p21 = p1ip[1 + (j + 1) * ld4];
                let p42 = p1ip[3 + (j + 2) * ld4];
                let p32 = p1ip[2 + (j + 2) * ld4];
                let p43 = p1ip[3 + (j + 3) * ld4];
                // The oracle's contraction exactly as stats.so arranges it —
                // the second term fully rounded, the diagonal product fused
                // into the first addition, every later term's final multiply
                // fusing into the running accumulator.
                let t2 = ((2.0 * p30) * b0) * b1;
                let mut acc = p40.spline_madd(b0 * b0, t2);
                acc = ((2.0 * p20) * b0).spline_madd(b2, acc);
                acc = ((2.0 * p10) * b0).spline_madd(b3, acc);
                acc = p41.spline_madd(b1 * b1, acc);
                acc = ((2.0 * p31) * b1).spline_madd(b2, acc);
                acc = ((2.0 * p21) * b1).spline_madd(b3, acc);
                acc = p42.spline_madd(b2 * b2, acc);
                acc = ((2.0 * p32) * b2).spline_madd(b3, acc);
                acc = p43.spline_madd(b3 * b3, acc);
                lev[i] = acc * (ws[i] * ws[i]);
            }
            // Evaluate criterion
            let mut df = 0.0;
            if *icrit == 1 {
                // Generalized CV
                let mut rss = *ssw;
                let mut sumw = 0.0;
                for i in 0..n {
                    let t = (ys[i] - sz[i]) * ws[i];
                    rss = t.spline_madd(t, rss);
                    df += lev[i];
                    sumw = ws[i].spline_madd(ws[i], sumw);
                }
                let scaled = penalt.spline_madd(df, *dofoff) / sumw;
                let rem = 1.0 - scaled;
                *crit = (rss / sumw) / (rem * rem);
            } else if *icrit == 2 {
                // Ordinary CV
                let mut c = 0.0;
                for i in 0..n {
                    let t = ((ys[i] - sz[i]) * ws[i]) / (1.0 - lev[i]);
                    c = t.spline_madd(t, c);
                }
                *crit = c / n as f64;
            } else {
                // df matching (icrit == 3) or df - dofoff (icrit == 4)
                for i in 0..n {
                    df += lev[i];
                }
                if *icrit == 3 {
                    *crit = 3.0 + (*dofoff - df).powi(2);
                } else {
                    *crit = df - *dofoff;
                }
            }
        }
    }
}
