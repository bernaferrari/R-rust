//! GNU's nmmin Nelder-Mead simplex optimizer, transliterated from
//! src/appl/optim.c with the same scaled-parameter callback contract.

// The transliteration keeps GNU's direct indexed simplex layout deliberately.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum NmError<E> {
    Config(String),
    Callback(E),
}

impl<E: Display> Display for NmError<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(f, "{message}"),
            Self::Callback(error) => write!(f, "{error}"),
        }
    }
}

impl<E: std::fmt::Debug + Display> Error for NmError<E> {}

pub trait NmCallback {
    type Error;
    /// Objective in GNU's scaled internal coordinates, already divided by fnscale.
    fn fn_value(&mut self, p: &[f64]) -> Result<f64, Self::Error>;
}

pub struct NmOutcome {
    /// Internal scaled parameters; callers multiply by parscale.
    pub scaled_par: Vec<f64>,
    /// Internal scaled value; callers multiply by fnscale.
    pub scaled_value: f64,
    pub fncount: i32,
    pub convergence: i32,
}

/// GNU nmmin exactly. The simplex stores parameters in columns precisely
/// as the original matrix(n, n + 1) layout arranges them.
pub fn nmmin<C: NmCallback>(
    n: usize,
    bvec: &mut [f64],
    callback: &mut C,
    abstol: f64,
    intol: f64,
    alpha: f64,
    beta: f64,
    gamma: f64,
    maxit: i32,
) -> Result<NmOutcome, NmError<C::Error>> {
    const BIG: f64 = 1.0e35;

    if maxit <= 0 {
        let value = callback.fn_value(bvec).map_err(NmError::Callback)?;
        return Ok(NmOutcome {
            scaled_par: bvec.to_vec(),
            scaled_value: value,
            fncount: 0,
            convergence: 0,
        });
    }

    let n1 = n + 1;
    let centroid_col = n + 1;
    let mut p = vec![vec![0.0f64; n + 2]; n + 1];
    let mut fail = 0i32;
    let mut f = callback.fn_value(bvec).map_err(NmError::Callback)?;
    if !f.is_finite() {
        return Err(NmError::Config(
            "function cannot be evaluated at initial parameters".to_string(),
        ));
    }
    let mut funcount = 1i32;
    let convtol = intol * (f.abs() + intol);
    p[n][0] = f;
    for i in 0..n {
        p[i][0] = bvec[i];
    }

    let mut l = 1usize;
    let mut size = 0.0f64;
    let mut step = 0.0f64;
    for i in 0..n {
        if 0.1 * bvec[i].abs() > step {
            step = 0.1 * bvec[i].abs();
        }
    }
    if step == 0.0 {
        step = 0.1;
    }
    for j in 2..=n1 {
        for i in 0..n {
            p[i][j - 1] = bvec[i];
        }
        let mut trystep = step;
        while p[j - 2][j - 1] == bvec[j - 2] {
            p[j - 2][j - 1] = bvec[j - 2] + trystep;
            trystep *= 10.0;
        }
        size += trystep;
    }
    let mut oldsize = size;
    let mut calcvert = true;
    let mut h;

    loop {
        if calcvert {
            for j in 0..n1 {
                if j + 1 != l {
                    for i in 0..n {
                        bvec[i] = p[i][j];
                    }
                    f = callback.fn_value(&bvec[..n]).map_err(NmError::Callback)?;
                    if !f.is_finite() {
                        f = BIG;
                    }
                    funcount += 1;
                    p[n][j] = f;
                }
            }
            calcvert = false;
        }

        let mut vl = p[n][l - 1];
        let mut vh = vl;
        h = l;
        for j in 1..=n1 {
            if j != l {
                f = p[n][j - 1];
                if f < vl {
                    l = j;
                    vl = f;
                }
                if f > vh {
                    h = j;
                    vh = f;
                }
            }
        }

        if vh <= vl + convtol || vl <= abstol {
            break;
        }

        for i in 0..n {
            let mut temp = -p[i][h - 1];
            for j in 0..n1 {
                temp += p[i][j];
            }
            p[i][centroid_col] = temp / n as f64;
        }
        for i in 0..n {
            bvec[i] = (1.0 + alpha) * p[i][centroid_col] - alpha * p[i][h - 1];
        }
        f = callback.fn_value(&bvec[..n]).map_err(NmError::Callback)?;
        if !f.is_finite() {
            f = BIG;
        }
        funcount += 1;
        let vr = f;
        if vr < vl {
            p[n][centroid_col] = f;
            for i in 0..n {
                let trial = gamma * bvec[i] + (1.0 - gamma) * p[i][centroid_col];
                p[i][centroid_col] = bvec[i];
                bvec[i] = trial;
            }
            f = callback.fn_value(&bvec[..n]).map_err(NmError::Callback)?;
            if !f.is_finite() {
                f = BIG;
            }
            funcount += 1;
            if f < vr {
                for i in 0..n {
                    p[i][h - 1] = bvec[i];
                }
                p[n][h - 1] = f;
            } else {
                for i in 0..n {
                    p[i][h - 1] = p[i][centroid_col];
                }
                p[n][h - 1] = vr;
            }
        } else {
            if vr < vh {
                for i in 0..n {
                    p[i][h - 1] = bvec[i];
                }
                p[n][h - 1] = vr;
            }

            for i in 0..n {
                bvec[i] = (1.0 - beta) * p[i][h - 1] + beta * p[i][centroid_col];
            }
            f = callback.fn_value(&bvec[..n]).map_err(NmError::Callback)?;
            if !f.is_finite() {
                f = BIG;
            }
            funcount += 1;

            if f < p[n][h - 1] {
                for i in 0..n {
                    p[i][h - 1] = bvec[i];
                }
                p[n][h - 1] = f;
            } else if vr >= vh {
                calcvert = true;
                size = 0.0;
                for j in 0..n1 {
                    if j + 1 != l {
                        for i in 0..n {
                            p[i][j] = beta * (p[i][j] - p[i][l - 1]) + p[i][l - 1];
                            size += (p[i][j] - p[i][l - 1]).abs();
                        }
                    }
                }
                if size < oldsize {
                    oldsize = size;
                } else {
                    fail = 10;
                    break;
                }
            }
        }

        if funcount > maxit {
            break;
        }
    }

    if funcount > maxit {
        fail = 1;
    }
    let scaled_value = p[n][l - 1];
    let scaled_par: Vec<f64> = (0..n).map(|i| p[i][l - 1]).collect();
    Ok(NmOutcome {
        scaled_par,
        scaled_value,
        fncount: funcount,
        convergence: fail,
    })
}
