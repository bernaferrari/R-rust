//! PORT reverse communication for nlminb, translated from R's port.c and
//! portsrc.f (bac583951b728e97b9786804d3b4081f0fe18df5, GPL-2.0-or-later).
//! All work is held by the caller. IV retains PORT's one-based offsets,
//! converted once at the boundary. Requests 1 and 2 return to the caller
//! for objective and gradient evaluation respectively. Without an analytic
//! gradient both request codes ask for objective evaluations.
mod algebra;
mod assess;
mod driver;
mod gradient;
mod hessian;
mod setup;
use crate::blas_madd;
use crate::qr::{ddot, dnrm2};
pub use setup::ivset;
type Bounds<'a> = Option<(&'a [f64], &'a [f64])>;

/// State of a single reverse-communication call. Retain the work arrays
/// unchanged across calls except for the requested callback result.
pub struct Iteration<'a> {
    pub bounds: Bounds<'a>,
    pub d: &'a mut [f64],
    pub fx: f64,
    pub g: Option<&'a mut [f64]>,
    pub iv: &'a mut [i32],
    pub v: &'a mut [f64],
    pub x: &'a mut [f64],
}
/// Advance without collecting printed trace lines.
pub fn step(
    bounds: Bounds<'_>,
    d: &mut [f64],
    fx: f64,
    g: Option<&mut [f64]>,
    iv: &mut [i32],
    v: &mut [f64],
    x: &mut [f64],
) -> Result<(), &'static str> {
    Iteration {
        bounds,
        d,
        fx,
        g,
        iv,
        v,
        x,
    }
    .advance(|_, _, _| {})
}

// Workspace for DRMNG and DRMNGB. All vector offsets are zero-based,
// including the packed lower triangular Cholesky factor at L.
const L: usize = 71;
const PIVOT: usize = 59;
struct Work {
    n: usize,
    x0: usize,
    step: usize,
    saved: usize,
    g0: usize,
    newton: usize,
    dg: usize,
    gradient: usize,
}
impl Work {
    fn hessian(n: usize, bounded: bool) -> Self {
        let x0 = algebra::row(n) + 2 * n;
        let stride = if bounded { 2 * n } else { n };
        let step = x0 + stride;
        let saved = step + stride;
        let dg = saved + n;
        let newton = dg + stride;
        Self {
            n,
            x0,
            step,
            saved,
            dg,
            newton,
            g0: 0,
            gradient: 0,
        }
    }

    fn new(n: usize, bounded: bool) -> Self {
        let x0 = L + n * (n + 1) / 2;
        let stride = if bounded { 2 * n } else { n };
        let step = x0 + stride;
        let saved = step + stride;
        let newton = saved + if bounded { n } else { 2 * n };
        let g0 = if bounded { newton + n } else { saved + n };
        let dg = newton + stride;
        let gradient = dg + stride + n + 6;
        Self {
            n,
            x0,
            step,
            saved,
            g0,
            newton,
            dg,
            gradient,
        }
    }
}
struct Driver<'a> {
    bounds: Bounds<'a>,
    d: &'a mut [f64],
    g: Option<&'a [f64]>,
    h: Option<&'a mut [f64]>,
    iv: &'a mut [i32],
    v: &'a mut [f64],
    x: &'a mut [f64],
    work: Work,
}
impl Driver<'_> {
    fn grad(&self, i: usize) -> f64 {
        match self.g {
            Some(g) => g[i],
            None => self.v[self.work.gradient + i],
        }
    }
    fn coord(&self, i: usize) -> usize {
        if self.bounds.is_none() {
            i
        } else {
            self.iv[PIVOT + i].unsigned_abs() as usize - 1
        }
    }
}
const DTOL: usize = 58;
const DTYPE: usize = 15;
const EPSLON: usize = 18;
const PHMNFC: usize = 19;
const PHMXFC: usize = 20;
const DGNORM: usize = 0;
const TOOBIG: usize = 1;
const DSTNRM: usize = 1;
const IVNEED: usize = 2;
const DST0: usize = 2;
const GTSTEP: usize = 3;
const VNEED: usize = 3;
const MODEL: usize = 4;
const STPPAR: usize = 4;
const NFCALL: usize = 5;
const NREDUC: usize = 5;
const NFGCAL: usize = 6;
const PREDUC: usize = 6;
const RADINC: usize = 7;
const RADIUS: usize = 7;
const RESTOR: usize = 8;
const RAD0: usize = 8;
const F: usize = 9;
const STAGE: usize = 9;
const STGLIM: usize = 10;
const FDIF: usize = 10;
const SWITCH: usize = 11;
const FLSTGD: usize = 11;
const XIRC: usize = 12;
const F0: usize = 12;
const GTSLST: usize = 13;
const PLSTGD: usize = 14;
const RADFAC: usize = 15;
const MXFCAL: usize = 16;
const RELDX: usize = 16;
const MXITER: usize = 17;
const DSTSAV: usize = 17;
const DECFAC: usize = 21;
const INCFAC: usize = 22;
const RDFCMN: usize = 23;
const INITH: usize = 24;
const RDFCMX: usize = 24;
const TUNER1: usize = 25;
const TUNER2: usize = 26;
const TUNER3: usize = 27;
const G: usize = 27;
const IRC: usize = 28;
const TUNER4: usize = 28;
const NGCALL: usize = 29;
const TUNER5: usize = 29;
const NITER: usize = 30;
const AFCTOL: usize = 30;
const MLSTGD: usize = 31;
const RFCTOL: usize = 31;
const KAGQT: usize = 32;
const XCTOL: usize = 32;
const NWTSTP: usize = 33;
const XFTOL: usize = 33;
const MODE: usize = 34;
const LMAX0: usize = 34;
const LMAXS: usize = 35;
const DG: usize = 36;
const SCTOL: usize = 36;
const DINIT: usize = 37;
const STEP: usize = 39;
const STLSTG: usize = 40;
const LMAT: usize = 41;
const ETA0: usize = 41;
const X0: usize = 42;
const BIAS: usize = 42;
const GTHG: usize = 43;
const GRDFAC: usize = 44;
const NEXTIV: usize = 45;
const NWTFAC: usize = 45;
const NEXTV: usize = 46;
const NC: usize = 47;
const G0: usize = 47;
const CNVCOD: usize = 54;
const SGIRC: usize = 56;
const PERM: usize = 57;

#[cfg(test)]
mod tests;
