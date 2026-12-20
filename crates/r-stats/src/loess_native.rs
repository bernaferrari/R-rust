//! Registered loess native routines.
//!
//! These pure functions mirror the argument and copy-back contracts of
//! loessc.c. The r-base foreign-interface adapter owns object conversion;
//! this module owns the numerical dispatch, workspace/prune layout, and the
//! distinction between outputs a GNU entry point writes and outputs it leaves
//! untouched.

#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::excessive_precision
)]
// GNU oracle literals deliberately record the exact printed decimal form; the
// Fortran-shaped workspace layout likewise remains explicit.
use crate::loessf::{self, LoessState};

/// The interpolator retains vertex coefficients and indices while computing
/// two dense leverage matrices. Prediction can additionally hold both row
/// vectors and a flattened copy. Direct fits skip the vertex workspace.
pub enum Workspace {
    Interpolate { span: f64, predictions: usize },
    Direct { queries: usize, matrices: usize },
}

pub fn check_workspace(
    heap: &r_core::heap::Heap,
    n: usize,
    d: usize,
    work: Workspace,
) -> Result<(), r_core::eval::EvalError> {
    use r_core::eval::EvalError;
    if !(1..=4).contains(&d) || n == 0 {
        return Err(EvalError::TypeError("invalid loess dimensions"));
    }
    let cells = match work {
        Workspace::Interpolate { span, predictions } => {
            let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
            let vertices = n.max(200).saturating_mul(nf).saturating_mul(d + 2);
            let dense = n.saturating_mul(n.max(predictions)).saturating_mul(2);
            vertices.saturating_add(dense)
        }
        Workspace::Direct { queries, matrices } => {
            n.saturating_mul(queries).saturating_mul(matrices)
        }
    };
    heap.check_allocation(cells, size_of::<f64>())
        .map_err(|_| EvalError::TypeError("LOESS workspace limit exceeded"))
}

fn expand(values: &[f64], n: usize) -> Vec<f64> {
    if values.len() == n {
        values.to_vec()
    } else if values.len() == 1 {
        vec![values[0]; n]
    } else {
        let mut out = vec![0.0; n];
        for i in 0..n {
            out[i] = values.get(i).copied().unwrap_or(1.0);
        }
        out
    }
}

fn coefficient_count(d: usize, degree: usize) -> usize {
    match degree {
        0 => 1,
        1 => d + 1,
        _ => ((d + 2) * (d + 1)) / 2,
    }
}

fn prune(
    state: &LoessState,
    _span: f64,
    _degree: usize,
    _setlf: bool,
) -> (Vec<i32>, Vec<i32>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let d = state.d;
    let nc = state.tess.nc;
    let nv = state.tess.nv;
    let vc = state.tess.vc;
    // loess_prune does not report the allocated workspace lengths. It
    // reports the one-based Fortran offsets iv(22) and iv(15), minus one.
    // Those offsets describe the tree/value blocks and deliberately do not
    // include nf/setlf-dependent trailing scratch storage.
    let nvmax = 200usize.max(state.n);
    let liv_offset = 50 + (vc + 3) * nvmax - 1;
    let lv_offset = 50 + (2 * d + 2) * nvmax - 1;
    let parameter = vec![
        d as i32,
        state.n as i32,
        vc as i32,
        nc as i32,
        nv as i32,
        liv_offset as i32,
        lv_offset as i32,
    ];
    let a = state.tess.a[1..=nc].iter().map(|v| *v as i32).collect();
    let xi = state.tess.xi[1..=nc].to_vec();
    let mut vert = vec![0.0; 2 * d];
    for k in 1..=d {
        vert[k - 1] = state.tess.vv(1, k);
        vert[(k - 1) + d] = state.tess.vv(vc, k);
    }
    let vval = state.vval[..(d + 1) * nv].to_vec();
    (parameter, a, xi, vert, vval)
}

fn ehg196(tau: usize, d: usize, f: f64) -> f64 {
    let one = |deg: usize| {
        let dk = coefficient_count(d, deg);
        let g1 = (-0.08125 * d as f64 + 0.13) * d as f64 + 1.05;
        (dk, dk as f64 * (1.0 + 0.0f64.max((g1 - f) / f)))
    };
    let (dka, trla) = one(1);
    let (dkb, trlb) = one(2);
    let alpha = (tau as f64 - dka as f64) / (dkb as f64 - dka as f64);
    (1.0 - alpha) * trla + alpha * trlb
}

pub struct RawOutput {
    pub fitted: Option<Vec<f64>>,
    pub parameter: Option<Vec<i32>>,
    pub a: Option<Vec<i32>>,
    pub xi: Option<Vec<f64>>,
    pub vert: Option<Vec<f64>>,
    pub vval: Option<Vec<f64>>,
    pub diagonal: Option<Vec<f64>>,
    pub trl: Option<f64>,
    pub delta1: Option<f64>,
    pub delta2: Option<f64>,
}

#[allow(clippy::too_many_arguments)] // mirrors GNU loessc.c raw entrypoint signature
pub fn raw(
    y: &[f64],
    x: &[f64],
    weights_in: &[f64],
    robust_in: &[f64],
    d: usize,
    n: usize,
    span: f64,
    degree: usize,
    cell: f64,
    surf_stat: &str,
    setlf: bool,
) -> RawOutput {
    let weights = expand(weights_in, n);
    let robust = expand(robust_in, n);
    let interpolate = surf_stat.starts_with("interpolate/");
    let statistics = surf_stat.rsplit('/').next().unwrap_or("");
    let mut out = RawOutput {
        fitted: None,
        parameter: None,
        a: None,
        xi: None,
        vert: None,
        vval: None,
        diagonal: None,
        trl: Some(0.0),
        delta1: None,
        delta2: None,
    };
    let tau = coefficient_count(d, degree);
    if interpolate {
        let rw = if statistics == "none" {
            robust
        } else {
            weights
        };
        let work = match statistics {
            "exact" => loessf::FitWork::Exact,
            "1.approx" => loessf::FitWork::Diagonal,
            _ => loessf::FitWork::Surface,
        };
        let state = loessf::interpolate(x, (n, d), y, &rw, (span, degree, cell), work);
        out.fitted = Some(state.fitted.clone());
        match statistics {
            "1.approx" => {
                out.diagonal = Some(state.diagonal.clone());
                let trl: f64 = state.diagonal.iter().sum();
                let (d1, d2) = loessf::lowesa(trl, n, d, tau, 0);
                out.trl = Some(trl);
                out.delta1 = Some(d1);
                out.delta2 = Some(d2);
            }
            "2.approx" => {
                let trl = ehg196(tau, d, span);
                let (d1, d2) = loessf::lowesa(trl, n, d, tau, 0);
                out.trl = Some(trl);
                out.delta1 = Some(d1);
                out.delta2 = Some(d2);
            }
            "exact" => {
                out.diagonal = Some(state.diagonal.clone());
                out.trl = Some(state.trl);
                out.delta1 = Some(state.delta1);
                out.delta2 = Some(state.delta2);
            }
            _ => {}
        }
        let (parameter, a, xi, vert, vval) = prune(&state, span, degree, setlf);
        out.parameter = Some(parameter);
        out.a = Some(a);
        out.xi = Some(xi);
        out.vert = Some(vert);
        out.vval = Some(vval);
        return out;
    }

    // Direct surfaces evaluate at the data order itself. statistics=none uses
    // the robustness-weight vector; statistics paths use case weights exactly
    // as loess_raw dispatches them.
    let rw = if statistics == "none" {
        robust
    } else {
        weights
    };
    let queries: Vec<Vec<f64>> = (0..n)
        .map(|i| (1..=d).map(|j| x[i + (j - 1) * n]).collect())
        .collect();
    let (fit, rows) = loessf::direct_fit_rows_multi(x, n, d, y, &rw, span, degree, &queries);
    out.fitted = Some(fit);
    match statistics {
        "approximate" => {
            // ihat=1 answers only the own-point response, through the
            // pseudoinverse unit-response path rather than the full-row sum.
            let mut diagonal = vec![0.0; n];
            for (l, row) in rows.iter().enumerate() {
                diagonal[l] = row[l];
            }
            let trl: f64 = diagonal.iter().sum();
            let (d1, d2) = loessf::lowesa(trl, n, d, tau, 0);
            out.diagonal = Some(diagonal);
            out.trl = Some(trl);
            out.delta1 = Some(d1);
            out.delta2 = Some(d2);
        }
        "exact" => {
            let m = n;
            let mut lmat = vec![0.0; n * n];
            for (l, row) in rows.iter().enumerate() {
                for j in 1..=n {
                    lmat[l + (j - 1) * m] = row[j - 1];
                }
            }
            let (trl, d1, d2) = loessf::lowesc(&mut lmat, n);
            let mut diagonal = vec![0.0; n];
            for i in 0..n {
                diagonal[i] = lmat[i + i * n];
            }
            out.diagonal = Some(diagonal);
            out.trl = Some(trl);
            out.delta1 = Some(d1);
            out.delta2 = Some(d2);
        }
        _ => {}
    }
    out
}

fn flatten_rows(rows: &[Vec<f64>], n: usize) -> Vec<f64> {
    let m = rows.len();
    let mut out = vec![0.0; n * m];
    for (l, row) in rows.iter().enumerate() {
        for j in 1..=n {
            out[l + (j - 1) * m] = row[j - 1];
        }
    }
    out
}

fn queries_from_column_major(xeval: &[f64], m: usize, d: usize) -> Vec<Vec<f64>> {
    (0..m)
        .map(|i| (1..=d).map(|j| xeval[i + (j - 1) * m]).collect())
        .collect()
}

#[allow(clippy::too_many_arguments)] // mirrors GNU loessc.c dfit entrypoint signature
pub fn dfit(
    y: &[f64],
    x: &[f64],
    xeval: &[f64],
    weights_in: &[f64],
    span: f64,
    degree: usize,
    d: usize,
    n: usize,
    m: usize,
) -> Vec<f64> {
    let weights = expand(weights_in, n);
    let queries = queries_from_column_major(xeval, m, d);
    loessf::direct_fit_rows_multi(x, n, d, y, &weights, span, degree, &queries).0
}

#[allow(clippy::too_many_arguments)] // mirrors GNU loessc.c dfitse entrypoint signature
pub fn dfitse(
    y: &[f64],
    x: &[f64],
    xeval: &[f64],
    weights_in: &[f64],
    robust_in: &[f64],
    family: i32,
    span: f64,
    degree: usize,
    d: usize,
    n: usize,
    m: usize,
) -> (Vec<f64>, Vec<f64>) {
    let weights = expand(weights_in, n);
    let robust = expand(robust_in, n);
    let queries = queries_from_column_major(xeval, m, d);
    let (fit0, rows) = loessf::direct_fit_rows_multi(x, n, d, y, &weights, span, degree, &queries);
    let mut fit = fit0;
    if family == 0 {
        // The symmetric path performs a second fit for the values but leaves
        // the first leverage matrix in L exactly as loess_dfitse arranges.
        fit = loessf::direct_fit_rows_multi(x, n, d, y, &robust, span, degree, &queries).0;
    }
    (fit, flatten_rows(&rows, n))
}

pub fn ifit(
    parameter: &[i32],
    a: &[i32],
    xi: &[f64],
    vert: &[f64],
    vval: &[f64],
    xeval: &[f64],
    m: usize,
) -> Option<Vec<f64>> {
    let d = usize::try_from(*parameter.first()?).ok()?;
    let nv = usize::try_from(*parameter.get(4)?).ok()?;
    if !(1..=4).contains(&d)
        || xeval.len() != d.checked_mul(m)?
        || vval.len() != (d + 1).checked_mul(nv)?
    {
        return None;
    }
    let tess = loessf::rebuild_tess(parameter, a, xi, vert)?;
    let mut query = [0.0; 4];
    Some(
        (0..m)
            .map(|i| {
                for (k, value) in query[..d].iter_mut().enumerate() {
                    *value = xeval[i + k * m];
                }
                loessf::ehg128(&query[..d], d, &tess, vval)
            })
            .collect(),
    )
}

#[allow(clippy::too_many_arguments)] // mirrors GNU loessc.c ise entrypoint signature
pub fn ise(
    y: &[f64],
    x: &[f64],
    xeval: &[f64],
    weights_in: &[f64],
    span: f64,
    degree: usize,
    cell: f64,
    d: usize,
    n: usize,
    m: usize,
) -> Vec<f64> {
    let weights = expand(weights_in, n);
    let state = loessf::loess_fit_exact_multi(x, n, d, y, &weights, span, degree, cell);
    let queries = queries_from_column_major(xeval, m, d);
    let rows: Vec<Vec<f64>> = queries
        .iter()
        .map(|q| loessf::hat_row_at(&state, q, n))
        .collect();
    flatten_rows(&rows, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oracle_inputs() -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        let x = vec![
            -1.0,
            -0.7142857142857143,
            -0.4285714285714286,
            -0.1428571428571429,
            0.1428571428571428,
            0.4285714285714284,
            0.7142857142857142,
            1.0,
        ];
        let y = vec![
            0.29552020666133955,
            0.5646424733950354,
            0.7833269096274833,
            0.9320390859672263,
            0.9974949866040544,
            0.9738476308781953,
            0.8632093666488737,
            0.6754631805511511,
        ];
        let weights = vec![
            0.5,
            0.6428571428571428,
            0.7857142857142857,
            0.9285714285714286,
            1.0714285714285714,
            1.2142857142857142,
            1.3571428571428572,
            1.5,
        ];
        let robust = vec![
            0.4,
            0.4857142857142857,
            0.5714285714285714,
            0.6571428571428571,
            0.7428571428571429,
            0.8285714285714286,
            0.9142857142857143,
            1.0,
        ];
        (x, y, weights, robust)
    }

    #[test]
    fn dfitse_matches_gnu_native_oracle() {
        let (x, y, weights, robust) = oracle_inputs();
        let wr: Vec<f64> = weights.iter().zip(&robust).map(|(a, b)| a * b).collect();
        let xeval = vec![-0.3, 0.4];
        let (fit, l) = dfitse(&y, &x, &xeval, &wr, &robust, 1, 0.9, 1, 1, 8, 2);
        let fit_oracle = [0.80197486350203462, 0.90064541162139999];
        let l_oracle = [
            0.054277811057605957,
            0.0,
            0.18883439225255325,
            0.0,
            0.26667492149161476,
            0.034386223729423702,
            0.27023087795165024,
            0.13946077917200467,
            0.18278685532361227,
            0.21915427204200466,
            0.037195141922963644,
            0.24254631291839296,
            0.0,
            0.22767032270206192,
            0.0,
            0.13678208943611198,
        ];
        assert_eq!(fit, fit_oracle);
        assert_eq!(l, l_oracle);
    }

    #[test]
    fn raw_interpolate_exact_matches_gnu_native_oracle() {
        let (x, y, weights, _) = oracle_inputs();
        let ones = vec![1.0; 8];
        let out = raw(
            &y,
            &x,
            &ones,
            &ones,
            1,
            8,
            0.9,
            1,
            0.2,
            "interpolate/exact",
            true,
        );
        let fit_oracle = [
            0.35687637612254547,
            0.54002203689544437,
            0.71441562711960049,
            0.87811699856269654,
            0.93978602067863193,
            0.88960589837949211,
            0.82661936104845368,
            0.75320108205489533,
        ];
        assert_eq!(out.fitted.unwrap(), fit_oracle);
        assert_eq!(out.parameter.unwrap(), vec![1, 8, 2, 15, 9, 1049, 849]);
        assert_eq!(out.trl.unwrap(), 2.8965872183858612);
        assert_eq!(out.delta1.unwrap(), 4.8314838625864276);
        assert_eq!(out.delta2.unwrap(), 4.6487319085426941);
        let _ = weights;
    }

    #[test]
    fn ifit_and_ise_match_gnu_native_oracles() {
        let (x, y, _, _) = oracle_inputs();
        let ones = vec![1.0; 8];
        let out = raw(
            &y,
            &x,
            &ones,
            &ones,
            1,
            8,
            0.9,
            1,
            0.2,
            "interpolate/exact",
            true,
        );
        let xeval = vec![-0.3, 0.4];
        let fit = ifit(
            &out.parameter.unwrap(),
            &out.a.unwrap(),
            &out.xi.unwrap(),
            &out.vert.unwrap(),
            &out.vval.unwrap(),
            &xeval,
            2,
        );
        assert_eq!(fit, Some(vec![0.79421369113582474, 0.89488372756747159]));
        let leverage = ise(&y, &x, &xeval, &ones, 0.9, 1, 0.2, 1, 8, 2);
        assert_eq!(
            leverage,
            vec![
                0.07693982990365511,
                0.0,
                0.17559457551064298,
                6.3139021690147788e-49,
                0.25930492966452462,
                0.040874960904824613,
                0.25122535395380602,
                0.14562039799957435,
                0.18255705153796606,
                0.21255871051364214,
                0.054378259429405114,
                0.22848717560749549,
                0.0,
                0.2184931207216608,
                0.0,
                0.15396563425280221,
            ]
        );
    }
}
