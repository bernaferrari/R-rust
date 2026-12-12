//! Linear-model least squares exactly as GNU's stats `lm.c` driver arranges
//! it: LINPACK `dqrdc2` factorization followed by `dqrsl`'s truncated solve
//! for every right-hand side.  The low-level kernel keeps `dqrls`'s pivoted
//! coefficient order; the fit assembly then applies GNU `lm.fit`'s NA padding
//! and inverse pivot permutation.  All arithmetic goes through the same scalar
//! LINPACK helpers as the QR primitive, statement-for-statement and without
//! reassociation.

use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_REAL_BITS, RObject};
use r_core::prim::{copy_with_attrib, eval_args, logical_or_na, named_list, vector_length};

use crate::qr::{admit_alloc, dims_of, dqrdc2_impl, linpack_apply, linpack_backsolve, stamp_dim};

/// Error admissions for the raw dqrls lattice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DqrlsError {
    /// The extents do not agree with the column-major input lengths.
    InvalidDimensions,
}

/// GNU `Cdqrls`'s raw result shape. `coefficients` is column-major `p × ny`
/// and remains in the factorization's pivot order exactly as the Fortran
/// `dqrls` answers it; callers performing GNU `lm.fit` assembly unpivot it
/// themselves. `residuals` and `effects` are column-major `n × ny`.
#[derive(Debug, Clone)]
pub struct DqrlsResult {
    pub qr: Vec<f64>,
    pub coefficients: Vec<f64>,
    pub residuals: Vec<f64>,
    pub effects: Vec<f64>,
    pub rank: usize,
    pub pivot: Vec<i32>,
    pub qraux: Vec<f64>,
    pub pivoted: bool,
}

/// GNU `dqrls` exactly: reduce `x` through `dqrdc2`, then solve the truncated
/// least-squares problem independently for each right-hand side through
/// `dqrsl(job = 1110)`. Inputs are column-major. No arithmetic is reordered:
/// Q' application, triangular back substitution, and residual projection all
/// reuse the same scalar loops backing the already-oracle-matched QR surface.
pub fn dqrls(
    x: &[f64],
    n: usize,
    p: usize,
    y: &[f64],
    ny: usize,
    tol: f64,
) -> Result<DqrlsResult, DqrlsError> {
    if x.len() != n.checked_mul(p).ok_or(DqrlsError::InvalidDimensions)?
        || y.len() != n.checked_mul(ny).ok_or(DqrlsError::InvalidDimensions)?
    {
        return Err(DqrlsError::InvalidDimensions);
    }

    let mut qr = x.to_vec();
    let mut qraux = vec![0.0f64; p];
    let mut pivot: Vec<i32> = (1..=p as i32).collect();
    let mut work = vec![0.0f64; 2 * p];
    let mut rank_i32 = 0i32;
    if p > 0 {
        dqrdc2_impl(
            &mut qr,
            n,
            n,
            p,
            tol,
            &mut rank_i32,
            &mut qraux,
            &mut pivot,
            &mut work,
        );
    }
    let rank = rank_i32.max(0) as usize;

    let mut coefficients = vec![0.0f64; p * ny];
    let mut residuals = vec![0.0f64; n * ny];
    // Cdqrls initializes effects as a shallow copy of y before entering the
    // Fortran kernel. In the rank-zero branch dqrls never writes qty, so the
    // input copy is exactly the required answer there.
    let mut effects = y.to_vec();

    if rank > 0 {
        for rhs in 0..ny {
            let row0 = rhs * n;
            let cbase = rhs * p;
            let ycol = &y[row0..row0 + n];

            // qty = Q' y. LINPACK's dqrsl copies y into qty before the
            // ascending reflector pass.
            let mut qty = ycol.to_vec();
            linpack_apply(&qr, n, &qraux, rank, &mut qty, true);

            // b starts as qty[1:k]. The triangular solve mutates it in the
            // reverse order of dqrsl's back substitution. Singularity is not
            // an error in dqrls: dqrsl's partially advanced b is retained in
            // exactly the same way when a zero diagonal is encountered.
            let mut coefb = qty[..rank].to_vec();
            let _ = linpack_backsolve(&qr, n, rank, &mut coefb);
            coefficients[cbase..cbase + rank].copy_from_slice(&coefb);

            // rsd starts as zero in the fitted leading coordinates and as the
            // orthogonal tail of qty after rank; the reverse reflector pass
            // then projects it back onto the observation coordinates.
            let mut rsd = vec![0.0f64; n];
            if rank < n {
                rsd[rank..n].copy_from_slice(&qty[rank..n]);
            }
            linpack_apply(&qr, n, &qraux, rank, &mut rsd, false);

            coefficients[cbase + rank..cbase + p].fill(0.0);
            residuals[row0..row0 + n].copy_from_slice(&rsd);
            effects[row0..row0 + n].copy_from_slice(&qty);
        }
    } else {
        for rhs in 0..ny {
            let row0 = rhs * n;
            residuals[row0..row0 + n].copy_from_slice(&y[row0..row0 + n]);
        }
    }

    let pivoted = pivot.iter().enumerate().any(|(i, &j)| j != i as i32 + 1);
    Ok(DqrlsResult {
        qr,
        coefficients,
        residuals,
        effects,
        rank,
        pivot,
        qraux,
        pivoted,
    })
}

/// Error admissions for GNU `lm.fit` assembly over the dqrls lattice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LmFitError {
    InvalidDimensions,
    NonFiniteX,
    NonFiniteY,
    SingularFit,
}

/// The numerical core of GNU `lm.fit`: coefficients are NA-padded in pivot
/// order and then inverse-permuted to the original column order; fitted values
/// are computed as `y - residuals`, not by a separate `x %*% beta` pass.
#[derive(Debug, Clone)]
pub struct LmFitCore {
    pub coefficients: Vec<f64>,
    pub residuals: Vec<f64>,
    pub effects: Vec<f64>,
    pub fitted_values: Vec<f64>,
    pub rank: usize,
    pub df_residual: usize,
    pub qr: Vec<f64>,
    pub qraux: Vec<f64>,
    pub pivot: Vec<i32>,
    pub pivoted: bool,
}

/// Assemble GNU `lm.fit(x, y, tol=tol, singular.ok=...)`'s numerical outputs
/// over column-major inputs. Names, dimnames, offsets, `assign`, weights, and
/// object attributes belong to the R-level wrapper lattice; this function is
/// deliberately the exact numerical core those wrappers can wire to.
pub fn lm_fit_core(
    x: &[f64],
    n: usize,
    p: usize,
    y: &[f64],
    ny: usize,
    tol: f64,
    singular_ok: bool,
) -> Result<LmFitCore, LmFitError> {
    if x.len() != n.checked_mul(p).ok_or(LmFitError::InvalidDimensions)?
        || y.len() != n.checked_mul(ny).ok_or(LmFitError::InvalidDimensions)?
    {
        return Err(LmFitError::InvalidDimensions);
    }
    if x.iter().any(|v| !v.is_finite()) {
        return Err(LmFitError::NonFiniteX);
    }
    if y.iter().any(|v| !v.is_finite()) {
        return Err(LmFitError::NonFiniteY);
    }
    let z = dqrls(x, n, p, y, ny, tol).map_err(|_| LmFitError::InvalidDimensions)?;
    if !singular_ok && z.rank < p {
        return Err(LmFitError::SingularFit);
    }

    let na = f64::from_bits(NA_REAL_BITS);
    let mut raw = z.coefficients.clone();
    let mut coefficients = vec![na; p * ny];
    for rhs in 0..ny {
        let base = rhs * p;
        // GNU first writes NA into the unused pivot-order rows r2, then the
        // permutation assignment scatters every row back to original-column
        // coordinates. Keeping those as two distinct steps preserves the
        // rank-deficient coefficient arrangement exactly.
        for j in z.rank..p {
            raw[base + j] = na;
        }
        for j in 0..p {
            let original_column = z.pivot[j] as usize - 1;
            coefficients[base + original_column] = raw[base + j];
        }
    }

    // GNU computes fitted.values as y - residuals after dqrls. This is not
    // bitwise interchangeable with forming xb independently, so keep the
    // subtraction lattice exactly.
    let mut fitted_values = vec![0.0f64; n * ny];
    for i in 0..n * ny {
        fitted_values[i] = y[i] - z.residuals[i];
    }

    Ok(LmFitCore {
        coefficients,
        residuals: z.residuals,
        effects: z.effects,
        fitted_values,
        rank: z.rank,
        df_residual: n.saturating_sub(z.rank),
        qr: z.qr,
        qraux: z.qraux,
        pivot: z.pivot,
        pivoted: z.pivoted,
    })
}

fn numeric_entries(heap: &Heap, value: ValueId) -> Option<Vec<f64>> {
    match heap.object(value) {
        Some(RObject::Real(v)) => Some(v.clone()),
        Some(RObject::Integer(v)) => Some(
            v.iter()
                .map(|e| {
                    if *e == i32::MIN {
                        f64::from_bits(NA_REAL_BITS)
                    } else {
                        *e as f64
                    }
                })
                .collect(),
        ),
        Some(RObject::Logical(v)) => Some(
            v.iter()
                .map(|e| {
                    if *e == i32::MIN {
                        f64::from_bits(NA_REAL_BITS)
                    } else {
                        *e as f64
                    }
                })
                .collect(),
        ),
        _ => None,
    }
}

fn copy_rhs_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    out: ValueId,
    y: ValueId,
) -> Result<ValueId, RSignal> {
    let mut out = out;
    for attr in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, y, attr) {
            out = copy_with_attrib(heap, interner, out, attr, av).map_err(RSignal::from)?;
        }
    }
    Ok(out)
}

/// Primitive-ready GNU `Cdqrls(x, y, tol, chk)` implementation. The returned
/// list has GNU's exact component order and raw pivot-order coefficients:
/// `qr`, `coefficients`, `residuals`, `effects`, `rank`, `pivot`, `qraux`,
/// `tol`, `pivoted`. Registration and the `.Call(C_Cdqrls, ...)` symbol wiring
/// live outside r-stats; this function is the complete numerical/result kernel
/// for that wiring.
pub fn cdqrls_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    let y = force_if_promise(heap, interner, operands[1])?;
    let tol_v = force_if_promise(heap, interner, operands[2])?;
    let chk = logical_or_na(heap, operands[3]).unwrap_or(false);

    let dims = dims_of(heap, interner, x).unwrap_or_default();
    if dims.len() != 2 {
        let message = if chk {
            "'x' is not a matrix"
        } else {
            "matrix argument expected"
        };
        return Err(EvalError::Condition(message.to_string()).into());
    }
    let (n, p) = (dims[0], dims[1]);
    let y_len = vector_length(heap, y).unwrap_or(0);
    let ny = y_len.checked_div(n).unwrap_or(0);
    if n.checked_mul(ny) != Some(y_len) {
        return Err(EvalError::Condition(format!(
            "dimensions of 'x' ({n},{p}) and 'y' ({y_len}) do not match"
        ))
        .into());
    }

    let xvals = numeric_entries(heap, x)
        .ok_or_else(|| RSignal::from(EvalError::Condition("'x' must be numeric".to_string())))?;
    let yvals = numeric_entries(heap, y)
        .ok_or_else(|| RSignal::from(EvalError::Condition("'y' must be numeric".to_string())))?;
    if xvals.len() != n.saturating_mul(p) {
        return Err(EvalError::Condition("matrix argument expected".to_string()).into());
    }
    if xvals.iter().any(|v| !v.is_finite()) {
        return Err(EvalError::Condition("NA/NaN/Inf in 'x'".to_string()).into());
    }
    if yvals.iter().any(|v| !v.is_finite()) {
        return Err(EvalError::Condition("NA/NaN/Inf in 'y'".to_string()).into());
    }
    let tol = match heap.object(tol_v) {
        Some(RObject::Real(v)) if !v.is_empty() => v[0],
        Some(RObject::Integer(v)) if !v.is_empty() => {
            if v[0] == i32::MIN {
                f64::from_bits(NA_REAL_BITS)
            } else {
                v[0] as f64
            }
        }
        Some(RObject::Logical(v)) if !v.is_empty() => {
            if v[0] == i32::MIN {
                f64::from_bits(NA_REAL_BITS)
            } else {
                v[0] as f64
            }
        }
        _ => f64::NAN,
    };

    admit_alloc(
        heap,
        n.saturating_mul(p)
            .saturating_add(p.saturating_mul(ny))
            .saturating_add(2usize.saturating_mul(n.saturating_mul(ny))),
        8,
    )?;
    let z = dqrls(&xvals, n, p, &yvals, ny, tol).map_err(|_| {
        RSignal::from(EvalError::Condition(
            "dimensions of 'x' and 'y' do not match".to_string(),
        ))
    })?;

    let qr_id = heap.alloc(RObject::Real(z.qr));
    let qr_id = stamp_dim(heap, interner, qr_id, n, p)?;
    let coefficients_id = heap.alloc(RObject::Real(z.coefficients));
    let coefficients_id = if ny > 1 {
        stamp_dim(heap, interner, coefficients_id, p, ny)?
    } else {
        coefficients_id
    };
    let residuals_id = heap.alloc(RObject::Real(z.residuals));
    let residuals_id = copy_rhs_attributes(heap, interner, residuals_id, y)?;
    let effects_id = heap.alloc(RObject::Real(z.effects));
    let effects_id = copy_rhs_attributes(heap, interner, effects_id, y)?;
    let rank_id = heap.alloc(RObject::Integer(vec![z.rank as i32]));
    let pivot_id = heap.alloc(RObject::Integer(z.pivot));
    let qraux_id = heap.alloc(RObject::Real(z.qraux));
    let pivoted_id = heap.alloc(RObject::Logical(vec![i32::from(z.pivoted)]));

    named_list(
        heap,
        interner,
        vec![
            ("qr", qr_id),
            ("coefficients", coefficients_id),
            ("residuals", residuals_id),
            ("effects", effects_id),
            ("rank", rank_id),
            ("pivot", pivot_id),
            ("qraux", qraux_id),
            ("tol", tol_v),
            ("pivoted", pivoted_id),
        ],
    )
}

#[cfg(test)]
mod tests {
    // The fixtures are GNU oracle outputs for the exact bits of these Rust
    // literals. Oracle probes transfer the inputs as C99 hexfloats because
    // R's decimal reader is not always correctly rounded for 17-digit decimals;
    // decimal-only transfer can probe a neighboring input. The final digits
    // remain load-bearing: bit equality is the regression signal.
    #![allow(clippy::excessive_precision)]
    use super::*;

    // Same pinned GNU dqrls, dqrdc2, dqrsl and reference BLAS sources
    // compiled with gfortran -O2 -ffp-contract=fast and =off respectively.
    fn assert_bits_slice(actual: &[f64], fused: &[f64], separate: &[f64]) {
        let expected = if crate::FUSED_BLAS { fused } else { separate };
        assert_eq!(actual.len(), expected.len());
        for (i, (&a, &e)) in actual.iter().zip(expected.iter()).enumerate() {
            assert_eq!(a.to_bits(), e.to_bits(), "index {i}: {a:.17e} vs {e:.17e}");
        }
    }

    #[test]
    fn dqrls_rank_deficient_matches_gnu_raw_and_lm_fit_assembly() {
        let x = vec![
            1.0, 1.0, 1.0, 1.0, 1.0, // intercept
            1.0, 2.0, 3.0, 4.0, 5.0, // x
            2.0, 4.0, 6.0, 8.0, 10.0, // z = 2x
        ];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let raw = dqrls(&x, 5, 3, &y, 1, 1e-7).unwrap();
        assert_eq!(raw.rank, 2);
        assert_eq!(raw.pivot, vec![1, 2, 3]);
        assert!(!raw.pivoted);
        // GNU C_Cdqrls coefficient rows remain in pivot order and unused rows
        // are zero, including the signed zero produced by the backsolve.
        assert_bits_slice(
            &raw.coefficients,
            &[-0.0, 1.0, 0.0],
            &[-7.944109290391273e-16, 1.0000000000000002, 0.0],
        );
        assert_bits_slice(
            &raw.residuals,
            &[
                8.8900597770872319e-17,
                -1.8762857029161872e-16,
                6.5680540820119201e-17,
                7.5922238151128429e-17,
                -4.28748064505012e-17,
            ],
            &[
                2.1836026323037226e-16,
                -4.137951793685634e-16,
                1.513997565690684e-16,
                6.514497204606371e-17,
                -2.1109812476941013e-17,
            ],
        );
        assert_bits_slice(
            &raw.effects,
            &[
                -6.7082039324993676,
                3.16227766016838,
                7.0022461302857282e-19,
                -4.9748139393314303e-17,
                -2.2923524533229604e-16,
            ],
            &[
                -6.708203932499368,
                3.1622776601683804,
                0.0,
                -2.220446049250313e-16,
                -4.440892098500626e-16,
            ],
        );

        let fit = lm_fit_core(&x, 5, 3, &y, 1, 1e-7, true).unwrap();
        assert_eq!(fit.rank, 2);
        assert_eq!(fit.df_residual, 3);
        assert_bits_slice(
            &fit.coefficients[..2],
            &[-0.0, 1.0],
            &[-7.944109290391273e-16, 1.0000000000000002],
        );
        assert!(fit.coefficients[2].is_nan());
        assert_bits_slice(
            &fit.fitted_values,
            &[0.99999999999999989, 2.0, 3.0, 4.0, 5.0],
            &[0.9999999999999998, 2.0000000000000004, 3.0, 4.0, 5.0],
        );
    }

    fn cbind(columns: &[&[f64]]) -> Vec<f64> {
        let n = columns.first().map_or(0, |col| col.len());
        assert!(columns.iter().all(|col| col.len() == n));
        let mut out = Vec::with_capacity(n * columns.len());
        for col in columns {
            out.extend_from_slice(col);
        }
        out
    }

    #[test]
    fn lm_fit_core_matches_gnu_longley_bit_exactly() {
        let intercept = vec![1.0; 16];
        let gnp_deflator = vec![
            83.0, 88.5, 88.2, 89.5, 96.2, 98.1, 99.0, 100.0, 101.2, 104.6, 108.4, 110.8, 112.6,
            114.2, 115.7, 116.9,
        ];
        let gnp = vec![
            234.289, 259.426, 258.054, 284.599, 328.975, 346.999, 365.385, 363.112, 397.469,
            419.18, 442.769, 444.546, 482.704, 502.601, 518.173, 554.894,
        ];
        let unemployed = vec![
            235.6, 232.5, 368.2, 335.1, 209.9, 193.2, 187.0, 357.8, 290.4, 282.2, 293.6, 468.1,
            381.3, 393.1, 480.6, 400.7,
        ];
        let armed_forces = vec![
            159.0, 145.6, 161.6, 165.0, 309.9, 359.4, 354.7, 335.0, 304.8, 285.7, 279.8, 263.7,
            255.2, 251.4, 257.2, 282.7,
        ];
        let population = vec![
            107.608, 108.632, 109.773, 110.929, 112.075, 113.27, 115.094, 116.219, 117.388,
            118.734, 120.445, 121.95, 123.366, 125.368, 127.852, 130.081,
        ];
        let year: Vec<f64> = (1947..=1962).map(|v| v as f64).collect();
        let employed = vec![
            60.323, 61.122, 60.171, 61.187, 63.221, 63.639, 64.989, 63.761, 66.019, 67.857, 68.169,
            66.513, 68.655, 69.564, 69.331, 70.551,
        ];
        let x = cbind(&[
            &intercept,
            &gnp_deflator,
            &gnp,
            &unemployed,
            &armed_forces,
            &population,
            &year,
        ]);
        let fit = lm_fit_core(&x, 16, 7, &employed, 1, 1e-7, true).unwrap();
        assert_eq!(fit.rank, 7);
        assert_eq!(fit.df_residual, 9);
        assert_bits_slice(
            &fit.coefficients,
            &[
                -3.48225863459581433e+03,
                1.50618722713726488e-02,
                -3.58191792925909511e-02,
                -2.02022980381682225e-02,
                -1.03322686717358808e-02,
                -5.11041056535796456e-02,
                1.82915146461354983e+00,
            ],
            &[
                -3482.258634595815,
                0.015061872271372779,
                -0.035819179292591,
                -0.02020229803816824,
                -0.010332268671735891,
                -0.051104105653579195,
                1.8291514646135503,
            ],
        );
        assert_bits_slice(
            &fit.fitted_values,
            &[
                6.00556599702402707e+01,
                6.12160139423988383e+01,
                6.01247128322424800e+01,
                6.15971146219309134e+01,
                6.29112854092397740e+01,
                6.38883112153297290e+01,
                6.51530489563956081e+01,
                6.37741803568663741e+01,
                6.60046952273999494e+01,
                6.74016059054481502e+01,
                6.81862689271148241e+01,
                6.65520550425226958e+01,
                6.88105499735953146e+01,
                6.96496713080421301e+01,
                6.89890684860392298e+01,
                7.07577578251937354e+01,
            ],
            &[
                60.05565997024027,
                61.21601394239884,
                60.12471283224248,
                61.59711462193091,
                62.911285409239774,
                63.88831121532973,
                65.15304895639561,
                63.774180356866374,
                66.00469522739995,
                67.40160590544815,
                68.18626892711482,
                66.5520550425227,
                68.81054997359531,
                69.64967130804213,
                68.98906848603923,
                70.75775782519374,
            ],
        );
        assert_bits_slice(
            &fit.residuals,
            &[
                2.67340029759730924e-01,
                -9.40139423988418516e-02,
                4.62871677575216189e-02,
                -4.10114621930914081e-01,
                3.09714590760225339e-01,
                -2.49311215329722780e-01,
                -1.64048956395602630e-01,
                -1.31803568663712151e-02,
                1.43047726000533615e-02,
                4.55394094551856088e-01,
                -1.72689271148325080e-02,
                -3.90550425226888764e-02,
                -1.55549973595315805e-01,
                -8.56713080421328405e-02,
                3.41931513960774647e-01,
                -2.06757825193739309e-01,
            ],
            &[
                0.2673400297597306,
                -0.09401394239884148,
                0.046287167757521716,
                -0.41011462193091386,
                0.30971459076022506,
                -0.2493112153297226,
                -0.16404895639560307,
                -0.013180356866370854,
                0.014304772600053278,
                0.45539409455185614,
                -0.017268927114832702,
                -0.039055042522688904,
                -0.15554997359531517,
                -0.08567130804213338,
                0.34193151396077426,
                -0.20675782519373875,
            ],
        );
    }

    #[test]
    fn lm_fit_core_matches_gnu_mixed_scale_bit_exactly() {
        let intercept = vec![1.0; 12];
        let xbig = vec![
            0.0,
            9090909.0909090918,
            18181818.181818184,
            27272727.27272727,
            36363636.363636367,
            45454545.454545461,
            54545454.545454539,
            63636363.636363633,
            72727272.727272734,
            81818181.818181828,
            90909090.909090921,
            100000000.0,
        ];
        let xsmall = vec![
            1.4285714285714286e-09,
            2.9397874852420303e-09,
            4.4510035419126327e-09,
            5.9622195985832352e-09,
            3.3057851239669424e-10,
            1.8417945690672964e-09,
            3.3530106257378984e-09,
            4.8642266824085005e-09,
            6.3754427390791022e-09,
            7.4380165289256206e-10,
            2.2550177095631641e-09,
            3.7662337662337666e-09,
        ];
        let y = vec![
            1.4285714285714286,
            2.0637544273907911,
            2.6989374262101533,
            3.334120425029516,
            1.8264462809917354,
            2.4616292798110981,
            3.0968122786304604,
            3.7319952774498226,
            4.3671782762691853,
            2.8595041322314052,
            3.4946871310507674,
            4.1298701298701301,
        ];
        let x = cbind(&[&intercept, &xbig, &xsmall]);
        let fit = lm_fit_core(&x, 12, 3, &y, 1, 1e-7, true).unwrap();
        assert_eq!(fit.rank, 3);
        assert_bits_slice(
            &fit.coefficients,
            &[
                9.99999999999999445e-01,
                2.00000000000000004e-08,
                3.00000000000000000e+08,
            ],
            &[0.9999999999999998, 2e-08, 299999999.99999994],
        );
        assert_bits_slice(
            &fit.fitted_values,
            &[
                1.42857142857142838e+00,
                2.06375442739079107e+00,
                2.69893742621015331e+00,
                3.33412042502951600e+00,
                1.82644628099173567e+00,
                2.46162927981109814e+00,
                3.09681227863046038e+00,
                3.73199527744982307e+00,
                4.36717827626918531e+00,
                2.85950413223140520e+00,
                3.49468713105076745e+00,
                4.12987012987013014e+00,
            ],
            &[
                1.4285714285714286,
                2.063754427390791,
                2.6989374262101533,
                3.334120425029516,
                1.8264462809917354,
                2.461629279811098,
                3.0968122786304604,
                3.7319952774498226,
                4.367178276269185,
                2.859504132231405,
                3.4946871310507674,
                4.12987012987013,
            ],
        );
        assert_bits_slice(
            &fit.residuals,
            &[
                1.43406452038405407e-16,
                -9.53179270919962387e-17,
                1.41537089122132002e-16,
                3.71575489278809359e-17,
                -2.44433596214321254e-16,
                4.19466266564088184e-17,
                1.08868276085609236e-16,
                -2.67006268593502130e-16,
                -9.29413639270385320e-17,
                7.47287637478251812e-17,
                -8.29802232315073562e-17,
                2.35034622480104091e-16,
            ],
            &[
                -3.75397658196601e-17,
                6.591940790335798e-17,
                -1.5018646868548106e-16,
                1.6043379910389691e-16,
                -7.230223374879767e-17,
                6.159467596456828e-17,
                1.9549158567793425e-16,
                -1.7021186569002025e-16,
                -9.182610720791214e-17,
                8.504767326940249e-18,
                -7.964292788472511e-17,
                1.0976513305989867e-16,
            ],
        );
    }

    #[test]
    fn dqrls_pivot_rotation_and_lm_na_padding_match_gnu() {
        let intercept = vec![1.0; 6];
        let xcol = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let zcol = vec![2.0, 4.0, 6.0, 8.0, 10.0, 12.0];
        let wcol = vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        let y = vec![3.0, 4.5, 7.0, 8.5, 11.0, 12.5];
        let x = cbind(&[&intercept, &xcol, &zcol, &wcol]);
        let raw = dqrls(&x, 6, 4, &y, 1, 1e-7).unwrap();
        assert_eq!(raw.rank, 3);
        assert_eq!(raw.pivot, vec![1, 2, 4, 3]);
        assert!(raw.pivoted);

        let fit = lm_fit_core(&x, 6, 4, &y, 1, 1e-7, true).unwrap();
        assert_eq!(fit.pivot, vec![1, 2, 4, 3]);
        assert_bits_slice(
            &[
                fit.coefficients[0],
                fit.coefficients[1],
                fit.coefficients[3],
            ],
            &[1.000000000000002, 1.9999999999999991, -0.49999999999999917],
            &[1.0000000000000004, 2.0, -0.5000000000000003],
        );
        assert!(fit.coefficients[2].is_nan());
        assert_bits_slice(
            &fit.fitted_values,
            &[3.0000000000000004, 4.5, 6.9999999999999991, 8.5, 11.0, 12.5],
            &[2.9999999999999996, 4.5, 7.0, 8.5, 11.0, 12.5],
        );
        assert_bits_slice(
            &fit.residuals,
            &[
                -6.1472787906167157e-16,
                3.077946231599687e-16,
                4.5555887575791967e-16,
                1.5830763604548531e-16,
                1.5916900330375163e-16,
                -4.6610225920545408e-16,
            ],
            &[
                2.6532367670253856e-16,
                -3.8454948534668977e-16,
                -1.0289707893885816e-16,
                3.4134869622716085e-16,
                -1.6242659776368029e-16,
                4.3200789119528934e-17,
            ],
        );
        assert_bits_slice(
            &fit.effects,
            &[
                -18.983545506569634,
                8.1873159739405921,
                -0.58554004376911895,
                7.6673219318624167e-16,
                4.5724031498131894e-16,
                3.8840985851380722e-16,
            ],
            &[
                -18.983545506569634,
                8.187315973940596,
                -0.5855400437691203,
                5.551115123125783e-17,
                -4.163336342344337e-16,
                -4.440892098500626e-16,
            ],
        );
    }

    #[test]
    fn lm_fit_core_matches_gnu_hilbert_rank_reduction_bit_exactly() {
        let n = 8usize;
        let mut h = vec![0.0f64; n * n];
        for j in 0..n {
            for i in 0..n {
                h[i + j * n] = 1.0 / (i + j + 1) as f64;
            }
        }
        let y = vec![
            2.7178571428571425,
            1.8289682539682539,
            1.428968253968254,
            1.1865440115440116,
            1.0198773448773448,
            0.89680042180042197,
            0.80156232656232662,
            0.72537185037185048,
        ];
        let fit = lm_fit_core(&h, n, n, &y, 1, 1e-7, true).unwrap();
        assert_eq!(fit.rank, 7);
        assert_eq!(fit.df_residual, 1);
        assert_bits_slice(
            &fit.coefficients[..7],
            &[
                1.00034058540238480e+00,
                9.81687934712660137e-01,
                1.23971956201466371e+00,
                -3.00005120043517703e-01,
                4.50608122700110059e+00,
                -3.96839385587568172e+00,
                4.54031722678459371e+00,
            ],
            &[
                1.0003405854024052,
                0.9816879347094054,
                1.2397195620602952,
                -0.3000051202578029,
                4.506081227441771,
                -3.9683938562870504,
                4.54031722692736,
            ],
        );
        assert!(fit.coefficients[7].is_nan());
        assert_bits_slice(
            &fit.fitted_values,
            &[
                2.71785714285717583e+00,
                1.82896825396639229e+00,
                1.42896825399338678e+00,
                1.18654401140438459e+00,
                1.01987734526131901e+00,
                8.96800421247499036e-01,
                8.01562326961659855e-01,
                7.25371850257755302e-01,
            ],
            &[
                2.717857142857176,
                1.8289682539663923,
                1.4289682539933868,
                1.1865440114043846,
                1.0198773452613192,
                0.8968004212474989,
                0.8015623269616599,
                0.7253718502577553,
            ],
        );
        assert_bits_slice(
            &fit.residuals,
            &[
                -3.32445275188732016e-14,
                1.86169353439187888e-12,
                -2.51328626534218276e-11,
                1.39627014496685519e-10,
                -3.83974289356416779e-10,
                5.52922976097973909e-10,
                -3.99333260180610027e-10,
                1.14095217115812288e-10,
            ],
            &[
                -3.324452918204439e-14,
                1.8616936308726124e-12,
                -2.5132863988701637e-11,
                1.3962702205260906e-10,
                -3.8397431043107265e-10,
                5.529230067873244e-10,
                -3.9933328254756304e-10,
                1.1409522355464131e-10,
            ],
        );
    }

    #[test]
    fn dqrls_multiple_right_hand_sides_match_gnu_column_major_layout() {
        let intercept = vec![1.0; 5];
        let xcol = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let x = cbind(&[&intercept, &xcol]);
        let y = vec![
            1.0, 2.0, 3.0, 4.0, 5.0, // first response
            2.0, 2.0, 4.0, 4.0, 6.0, // second response
        ];
        let fit = lm_fit_core(&x, 5, 2, &y, 2, 1e-7, true).unwrap();
        assert_eq!(fit.rank, 2);
        assert_bits_slice(
            &fit.coefficients,
            &[-0.0, 1.0, 0.60000000000000175, 0.99999999999999956],
            &[
                -7.944109290391273e-16,
                1.0000000000000002,
                0.6000000000000016,
                0.9999999999999997,
            ],
        );
        assert_bits_slice(
            &fit.residuals,
            &[
                8.8900597770872319e-17,
                -1.8762857029161872e-16,
                6.5680540820119201e-17,
                7.5922238151128429e-17,
                -4.28748064505012e-17,
                0.40000000000000024,
                -0.60000000000000042,
                0.39999999999999991,
                -0.59999999999999987,
                0.40000000000000019,
            ],
            &[
                2.1836026323037226e-16,
                -4.137951793685634e-16,
                1.513997565690684e-16,
                6.514497204606371e-17,
                -2.1109812476941013e-17,
                0.4000000000000004,
                -0.6000000000000008,
                0.39999999999999974,
                -0.6000000000000001,
                0.40000000000000063,
            ],
        );
        assert_bits_slice(
            &fit.effects,
            &[
                -6.7082039324993676,
                3.16227766016838,
                7.0022461302857282e-19,
                -4.9748139393314303e-17,
                -2.2923524533229604e-16,
                -8.0498447189992426,
                3.1622776601683786,
                0.15021294012346856,
                -1.0539510127066638,
                -0.25811496553679641,
            ],
            &[
                -6.708203932499368,
                3.1622776601683804,
                0.0,
                -2.220446049250313e-16,
                -4.440892098500626e-16,
                -8.049844718999243,
                3.162277660168379,
                0.1502129401234682,
                -1.0539510127066642,
                -0.25811496553679625,
            ],
        );
    }
}
