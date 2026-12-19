//! GNU's cgmin conjugate-gradient optimizer, transliterated from
//! src/appl/optim.c with the same scaled-parameter callback contract.

// The transliteration keeps GNU's control-flow and indexed vector layout
// deliberately close to the reference C.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum CgError<E> {
    Config(String),
    Callback(E),
}

impl<E: Display> Display for CgError<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(f, "{message}"),
            Self::Callback(error) => write!(f, "{error}"),
        }
    }
}

impl<E: std::fmt::Debug + Display> Error for CgError<E> {}

pub trait CgCallback {
    type Error;
    fn fn_value(&mut self, p: &[f64]) -> Result<f64, Self::Error>;
    fn gr_value(&mut self, p: &[f64], out: &mut [f64]) -> Result<(), Self::Error>;
}

pub struct CgOutcome {
    /// GNU's output convention — the X vector exactly as cgmin leaves it,
    /// in internal scaled parameters.
    pub scaled_par: Vec<f64>,
    /// Internal scaled value; callers multiply by fnscale.
    pub scaled_value: f64,
    pub fncount: i32,
    pub grcount: i32,
    pub convergence: i32,
}

/// GNU cgmin exactly, including the unusual output behavior in which X is
/// the last pre-linesearch point rather than necessarily the final trial.
pub fn cgmin<C: CgCallback>(
    n: usize,
    bvec: &mut [f64],
    callback: &mut C,
    abstol: f64,
    intol: f64,
    cg_type: i32,
    maxit: i32,
) -> Result<CgOutcome, CgError<C::Error>> {
    const STEPREDN: f64 = 0.2;
    const ACCTOL: f64 = 0.0001;
    const RELTEST: f64 = 10.0;

    if maxit <= 0 {
        let value = callback.fn_value(bvec).map_err(CgError::Callback)?;
        return Ok(CgOutcome {
            scaled_par: bvec.to_vec(),
            scaled_value: value,
            fncount: 0,
            grcount: 0,
            convergence: 0,
        });
    }
    if !(1..=3).contains(&cg_type) {
        return Err(CgError::Config(
            "unknown type in \"CG\" method of 'optim'".to_string(),
        ));
    }

    let mut c = vec![0.0f64; n];
    let mut g = vec![0.0f64; n];
    let mut t = vec![0.0f64; n];
    let mut x = vec![0.0f64; n];
    let setstep = 1.7;
    let cyclimit = n as i32;
    let tol = intol * n as f64 * intol.sqrt();
    let mut f = callback.fn_value(bvec).map_err(CgError::Callback)?;
    if !f.is_finite() {
        return Err(CgError::Config(
            "function cannot be evaluated at initial parameters".to_string(),
        ));
    }
    let mut fmin = f;
    let mut funcount = 1i32;
    let mut gradcount = 0i32;
    let mut count: usize;
    let mut g1: f64;
    let mut steplength = 1.0f64;
    let mut cycle;

    'outer: loop {
        for i in 0..n {
            t[i] = 0.0;
            c[i] = 0.0;
        }
        cycle = 0;
        let mut oldstep = 1.0;
        count = 0;
        loop {
            cycle += 1;
            gradcount += 1;
            if gradcount > maxit {
                return Ok(CgOutcome {
                    scaled_par: x,
                    scaled_value: fmin,
                    fncount: funcount,
                    grcount: gradcount,
                    convergence: 1,
                });
            }
            callback.gr_value(bvec, &mut g).map_err(CgError::Callback)?;
            // cgmin's scalar products and trial points follow the same
            // contraction policy as the pinned reference BLAS.
            g1 = 0.0;
            let mut g2 = 0.0;
            for i in 0..n {
                x[i] = bvec[i];
                match cg_type {
                    1 => {
                        g1 = crate::blas_madd(g[i], g[i], g1);
                        g2 = crate::blas_madd(c[i], c[i], g2);
                    }
                    2 => {
                        g1 = crate::blas_madd(g[i], g[i] - c[i], g1);
                        g2 = crate::blas_madd(c[i], c[i], g2);
                    }
                    3 => {
                        g1 = crate::blas_madd(g[i], g[i] - c[i], g1);
                        g2 = crate::blas_madd(t[i], g[i] - c[i], g2);
                    }
                    _ => unreachable!(),
                }
                c[i] = g[i];
            }
            if g1 > tol {
                let g3 = if g2 > 0.0 { g1 / g2 } else { 1.0 };
                let mut gradproj = 0.0;
                for i in 0..n {
                    t[i] = crate::blas_madd(t[i], g3, -g[i]);
                    gradproj = crate::blas_madd(t[i], g[i], gradproj);
                }
                steplength = oldstep;
                let mut accpoint = false;
                loop {
                    count = 0;
                    for i in 0..n {
                        bvec[i] = crate::blas_madd(steplength, t[i], x[i]);
                        if RELTEST + x[i] == RELTEST + bvec[i] {
                            count += 1;
                        }
                    }
                    if count < n {
                        f = callback.fn_value(bvec).map_err(CgError::Callback)?;
                        funcount += 1;
                        accpoint = f.is_finite() && f <= fmin + gradproj * steplength * ACCTOL;
                        if !accpoint {
                            steplength *= STEPREDN;
                        } else {
                            fmin = f;
                        }
                    }
                    if count == n || accpoint {
                        break;
                    }
                }
                if count < n {
                    let mut newstep = 2.0 * (f - fmin - gradproj * steplength);
                    if newstep > 0.0 {
                        newstep = -(gradproj * steplength * steplength / newstep);
                        for i in 0..n {
                            bvec[i] = crate::blas_madd(newstep, t[i], x[i]);
                        }
                        fmin = f;
                        f = callback.fn_value(bvec).map_err(CgError::Callback)?;
                        funcount += 1;
                        if f < fmin {
                            fmin = f;
                        } else {
                            for i in 0..n {
                                bvec[i] = crate::blas_madd(steplength, t[i], x[i]);
                            }
                        }
                    }
                }
            }
            oldstep = setstep * steplength;
            if oldstep > 1.0 {
                oldstep = 1.0;
            }
            if !(count != n && g1 > tol && cycle != cyclimit) {
                break;
            }
        }
        if !((cycle != 1) || ((count != n) && (g1 > tol) && fmin > abstol)) {
            break 'outer;
        }
    }

    Ok(CgOutcome {
        scaled_par: x,
        scaled_value: fmin,
        fncount: funcount,
        grcount: gradcount,
        convergence: 0,
    })
}
