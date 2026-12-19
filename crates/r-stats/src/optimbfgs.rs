//! GNU's vmmin BFGS variable-metric optimizer, transliterated from
//! src/appl/optim.c with the same scaled-parameter callback contract.

// The transliteration keeps GNU vmmin's parameter list and indexed
// triangular-array recursion deliberately.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]

use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum BfgsError<E> {
    Config(String),
    Callback(E),
}

impl<E: Display> Display for BfgsError<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(f, "{message}"),
            Self::Callback(error) => write!(f, "{error}"),
        }
    }
}

impl<E: std::fmt::Debug + Display> Error for BfgsError<E> {}

pub trait BfgsCallback {
    type Error;
    /// Objective in GNU's scaled internal coordinates, already divided by fnscale.
    fn fn_value(&mut self, p: &[f64]) -> Result<f64, Self::Error>;
    /// Gradient in GNU's scaled internal coordinates, already scaled by
    /// parscale/fnscale.
    fn gr_value(&mut self, p: &[f64], out: &mut [f64]) -> Result<(), Self::Error>;
}

pub struct BfgsOutcome {
    /// Internal scaled parameters; callers multiply by parscale.
    pub scaled_par: Vec<f64>,
    /// Internal scaled value; callers multiply by fnscale.
    pub scaled_value: f64,
    pub fncount: i32,
    pub grcount: i32,
    pub convergence: i32,
}

/// GNU vmmin exactly. `mask` selects the free variables; stats' optim
/// entry currently passes an all-true mask, but the triangular storage is
/// kept general exactly as the appl entry arranges it.
pub fn vmmin<C: BfgsCallback>(
    n0: usize,
    b: &mut [f64],
    callback: &mut C,
    maxit: i32,
    _trace: bool,
    mask: &[bool],
    abstol: f64,
    reltol: f64,
    nreport: i32,
) -> Result<BfgsOutcome, BfgsError<C::Error>> {
    const STEPREDN: f64 = 0.2;
    const ACCTOL: f64 = 0.0001;
    const RELTEST: f64 = 10.0;

    if maxit <= 0 {
        let value = callback.fn_value(b).map_err(BfgsError::Callback)?;
        return Ok(BfgsOutcome {
            scaled_par: b.to_vec(),
            scaled_value: value,
            fncount: 0,
            grcount: 0,
            convergence: 0,
        });
    }
    if nreport <= 0 {
        return Err(BfgsError::Config(
            "REPORT must be > 0 (method = \"BFGS\")".to_string(),
        ));
    }
    let mut l = Vec::new();
    for (i, active) in mask.iter().enumerate().take(n0) {
        if *active {
            l.push(i);
        }
    }
    let n = l.len();
    let mut g = vec![0.0f64; n0];
    let mut t = vec![0.0f64; n];
    let mut x = vec![0.0f64; n];
    let mut c = vec![0.0f64; n];
    let mut bm = vec![vec![0.0f64; n]; n];
    let mut f = callback.fn_value(b).map_err(BfgsError::Callback)?;
    if !f.is_finite() {
        return Err(BfgsError::Config(
            "initial value in 'vmmin' is not finite".to_string(),
        ));
    }
    let mut fmin = f;
    let mut funcount = 1i32;
    let mut gradcount = 1i32;
    callback.gr_value(b, &mut g).map_err(BfgsError::Callback)?;
    let mut iter = 1i32;
    let mut ilast = gradcount;
    let mut count;

    loop {
        if ilast == gradcount {
            for i in 0..n {
                for j in 0..i {
                    bm[i][j] = 0.0;
                }
                bm[i][i] = 1.0;
            }
        }
        for i in 0..n {
            x[i] = b[l[i]];
            c[i] = g[l[i]];
        }
        let mut gradproj = 0.0;
        for i in 0..n {
            let mut s = 0.0;
            for j in 0..=i {
                s = (-bm[i][j]).mul_add(g[l[j]], s);
            }
            for j in i + 1..n {
                s = (-bm[j][i]).mul_add(g[l[j]], s);
            }
            t[i] = s;
            gradproj = s.mul_add(g[l[i]], gradproj);
        }

        if gradproj < 0.0 {
            let mut steplength: f64 = 1.0;
            let mut accpoint = false;
            loop {
                count = 0;
                for i in 0..n {
                    b[l[i]] = steplength.mul_add(t[i], x[i]);
                    if RELTEST + x[i] == RELTEST + b[l[i]] {
                        count += 1;
                    }
                }
                if count < n {
                    f = callback.fn_value(b).map_err(BfgsError::Callback)?;
                    funcount += 1;
                    accpoint = f.is_finite() && f <= (gradproj * steplength).mul_add(ACCTOL, fmin);
                    if !accpoint {
                        steplength *= STEPREDN;
                    }
                }
                if count == n || accpoint {
                    break;
                }
            }
            let enough = (f > abstol) && (f - fmin).abs() > reltol * (fmin.abs() + reltol);
            if !enough {
                count = n;
                fmin = f;
            }
            if count < n {
                fmin = f;
                callback.gr_value(b, &mut g).map_err(BfgsError::Callback)?;
                gradcount += 1;
                iter += 1;
                let mut d1 = 0.0;
                for i in 0..n {
                    t[i] *= steplength;
                    c[i] = g[l[i]] - c[i];
                    d1 = t[i].mul_add(c[i], d1);
                }
                if d1 > 0.0 {
                    let mut d2 = 0.0;
                    for i in 0..n {
                        let mut s = 0.0;
                        for j in 0..=i {
                            s = bm[i][j].mul_add(c[j], s);
                        }
                        for j in i + 1..n {
                            s = bm[j][i].mul_add(c[j], s);
                        }
                        x[i] = s;
                        d2 = s.mul_add(c[i], d2);
                    }
                    d2 = 1.0 + d2 / d1;
                    for i in 0..n {
                        for j in 0..=i {
                            let first = (d2 * t[i]).mul_add(t[j], -(x[i] * t[j]));
                            let numerator = (-t[i]).mul_add(x[j], first);
                            bm[i][j] += numerator / d1;
                        }
                    }
                } else {
                    ilast = gradcount;
                }
            } else if ilast < gradcount {
                count = 0;
                ilast = gradcount;
            }
        } else {
            count = 0;
            if ilast == gradcount {
                count = n;
            } else {
                ilast = gradcount;
            }
        }
        if iter >= maxit {
            break;
        }
        if gradcount - ilast > 2 * n as i32 {
            ilast = gradcount;
        }
        if count == n && ilast == gradcount {
            break;
        }
    }
    let convergence = if iter >= maxit { 1 } else { 0 };
    Ok(BfgsOutcome {
        scaled_par: b.to_vec(),
        scaled_value: fmin,
        fncount: funcount,
        grcount: gradcount,
        convergence,
    })
}
