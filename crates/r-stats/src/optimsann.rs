//! GNU's samin simulated-annealing optimizer, transliterated from
//! src/appl/optim.c with the same scaled-parameter callback contract.

use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Debug)]
pub enum SannError<E> {
    Config(String),
    Callback(E),
}

impl<E: Display> Display for SannError<E> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(f, "{message}"),
            Self::Callback(error) => write!(f, "{error}"),
        }
    }
}

impl<E: std::fmt::Debug + Display> Error for SannError<E> {}

pub trait SannCallback {
    type Error;
    /// Objective in GNU's scaled internal lattice, already divided by fnscale.
    fn fn_value(&mut self, p: &[f64]) -> Result<f64, Self::Error>;
    /// Candidate generation in GNU's scaled lattice. The adapter supplies
    /// either the user generator or the default Gaussian Markov kernel.
    fn candidate(&mut self, p: &[f64], scale: f64, out: &mut [f64]) -> Result<(), Self::Error>;
    /// The session's uniform stream exactly as unif_rand supplies it.
    fn unif(&mut self) -> f64;
}

pub struct SannOutcome {
    /// Best internal scaled parameters; callers multiply by parscale.
    pub scaled_par: Vec<f64>,
    /// Internal scaled best value; callers multiply by fnscale.
    pub scaled_value: f64,
}

/// GNU samin exactly. The caller performs GetRNGstate/PutRNGstate around
/// this lattice exactly as the reference external arranges.
pub fn samin<C: SannCallback>(
    n: usize,
    pb: &mut [f64],
    callback: &mut C,
    maxit: i32,
    tmax: i32,
    temp: f64,
) -> Result<SannOutcome, SannError<C::Error>> {
    const E1: f64 = 1.7182818;
    const BIG: f64 = 1.0e35;

    if n == 0 {
        let value = callback.fn_value(pb).map_err(SannError::Callback)?;
        return Ok(SannOutcome {
            scaled_par: pb.to_vec(),
            scaled_value: value,
        });
    }
    let mut p = vec![0.0f64; n];
    let mut ptry = vec![0.0f64; n];
    let mut yb = callback.fn_value(pb).map_err(SannError::Callback)?;
    if !yb.is_finite() {
        yb = BIG;
    }
    p.copy_from_slice(&pb[..n]);
    let mut y = yb;
    let scale = 1.0 / temp;
    let mut its = 1i32;
    while its < maxit {
        let t = temp / r_system_math::host_log(its as f64 + E1);
        let mut k = 1i32;
        while k <= tmax && its < maxit {
            callback
                .candidate(&p, scale * t, &mut ptry)
                .map_err(SannError::Callback)?;
            let mut ytry = callback.fn_value(&ptry).map_err(SannError::Callback)?;
            if !ytry.is_finite() {
                ytry = BIG;
            }
            let dy = ytry - y;
            if dy <= 0.0 || callback.unif() < r_system_math::host_exp(-dy / t) {
                p.copy_from_slice(&ptry);
                y = ytry;
                if y <= yb {
                    pb[..n].copy_from_slice(&p);
                    yb = y;
                }
            }
            its += 1;
            k += 1;
        }
    }
    Ok(SannOutcome {
        scaled_par: pb.to_vec(),
        scaled_value: yb,
    })
}
