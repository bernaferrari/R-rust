//! `rbart` driver — `qsbart.f`'s scratch arrangement as owned vectors —
//! plus `bvalus` evaluation wrapper.

use super::basis::bvalue;
use super::sbart::sbart_;

pub struct SplineFitResult {
    pub coef: Vec<f64>,
    pub ty: Vec<f64>,
    pub lev: Vec<f64>,
    pub spar: f64,
    pub ratio: f64,
    pub lspar: f64,
    pub crit: f64,
    pub iter: i32,
    pub ier: i32,
    pub scratch: Vec<f64>,
}

/// The rbart arrangement exactly as qsbart.f lays it out — scratch
/// regions riding one flat vector in the original's offsets, isetup 2
/// when spar is lambda.
pub fn rbart_fit(
    penalt: f64,
    dofoff: f64,
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    ssw: f64,
    knot: &[f64],
    icrit: i32,
    ispar: i32,
    iter_max: i32,
    spar_is_lambda: bool,
    spar_in: f64,
    lspar_in: f64,
    uspar: f64,
    tol: f64,
    eps: f64,
    lev_len: usize,
    ld4: i32,
    ldnk: i32,
) -> SplineFitResult {
    let n = xs.len() as i32;
    let nk = (knot.len() - 4) as i32;
    let nku = nk as usize;
    let mut ws = ws.to_vec();
    let mut coef = vec![0.0_f64; nku];
    let mut sz = vec![0.0_f64; xs.len()];
    let mut lev = vec![0.0_f64; lev_len.max(1)];
    let mut crit = 0.0_f64;
    let mut spar = spar_in;
    let mut iter = iter_max;
    let mut lspar = lspar_in;
    let mut ratio = -1.0_f64;
    let mut isetup: i32 = if spar_is_lambda { 2 } else { 0 };
    let mut ier: i32 = 0;

    // the scratch layout exactly as qsbart.f's offsets arrange —
    // xwy, hs0..3, sg0..3, abd[ld4 x nk], p1ip[ld4 x nk], p2ip[ldnk x nk]
    let mut xwy = vec![0.0_f64; nku];
    let mut hs0 = vec![0.0_f64; nku];
    let mut hs1 = vec![0.0_f64; nku];
    let mut hs2 = vec![0.0_f64; nku];
    let mut hs3 = vec![0.0_f64; nku];
    let mut sg0 = vec![0.0_f64; nku];
    let mut sg1 = vec![0.0_f64; nku];
    let mut sg2 = vec![0.0_f64; nku];
    let mut sg3 = vec![0.0_f64; nku];
    let mut abd = vec![0.0_f64; ld4 as usize * nku];
    let mut p1ip = vec![0.0_f64; ld4 as usize * nku];
    let mut p2ip = vec![0.0_f64; ldnk as usize * nku];

    sbart_(
        &penalt,
        &dofoff,
        xs,
        ys,
        &mut ws,
        &ssw,
        &n,
        knot,
        &nk,
        &mut coef,
        &mut sz,
        &mut lev,
        &mut crit,
        &icrit,
        &mut spar,
        &ispar,
        &mut iter,
        &mut lspar,
        &uspar,
        &tol,
        &eps,
        &mut ratio,
        &mut isetup,
        &mut xwy,
        &mut hs0,
        &mut hs1,
        &mut hs2,
        &mut hs3,
        &mut sg0,
        &mut sg1,
        &mut sg2,
        &mut sg3,
        &mut abd,
        &mut p1ip,
        &mut p2ip,
        &ld4,
        &ldnk,
        &mut ier,
    );

    // flatten scratch in the original's offsets for keep.stuff consumers —
    // XWy at 1..nk, XWX at nk+1..5nk, Sigma at 5nk+1..9nk, R at 9nk+1..
    let mut scratch = vec![0.0_f64; 18 * nku + 1];
    scratch[..nku].copy_from_slice(&xwy);
    scratch[nku..2 * nku].copy_from_slice(&hs0);
    scratch[2 * nku..3 * nku].copy_from_slice(&hs1);
    scratch[3 * nku..4 * nku].copy_from_slice(&hs2);
    scratch[4 * nku..5 * nku].copy_from_slice(&hs3);
    scratch[5 * nku..6 * nku].copy_from_slice(&sg0);
    scratch[6 * nku..7 * nku].copy_from_slice(&sg1);
    scratch[7 * nku..8 * nku].copy_from_slice(&sg2);
    scratch[8 * nku..9 * nku].copy_from_slice(&sg3);
    scratch[9 * nku..9 * nku + ld4 as usize * nku].copy_from_slice(&abd);

    SplineFitResult {
        coef,
        ty: sz,
        lev,
        spar,
        ratio,
        lspar,
        crit,
        iter,
        ier,
        scratch,
    }
}

/// bvalus exactly as the Fortran loop arranges — bvalue per point.
pub fn bvalus(knot: &[f64], coef: &[f64], x: &[f64], order: i32) -> Vec<f64> {
    x.iter()
        .map(|&xi| bvalue(knot, coef, 4, xi, order))
        .collect()
}
