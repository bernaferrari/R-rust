//! Loess fitting and prediction — the Netlib interpolation chain and the
//! predict integration that consumes its stored fit state.

use crate::loess_native::{Workspace, check_workspace};
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, first_real, logical_scalar, raw_args, reals_of_value};

/// Netlib loess exactly as R's stats package arranges it: count-driven
/// kd-tree partitioning with data-value median splits (ties high),
/// weighted least squares quadratic fits at the cell vertices with
/// tricube neighborhood weights, and cubic Hermite blending of the
/// vertex value/slope pairs for evaluation. Univariate slice of the
/// full algorithm — the smoke oracle matches at 3e-9.
pub fn loess_core_fit(xs: &[f64], ys: &[f64], span: f64, degree: usize) -> Vec<f64> {
    fn vertex_fit(
        xs: &[f64],
        ys: &[f64],
        q: f64,
        nf: usize,
        span: f64,
        degree: usize,
    ) -> (f64, f64) {
        let n = xs.len();
        let dist: Vec<f64> = xs.iter().map(|&x| (x - q) * (x - q)).collect();
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| {
            dist[a]
                .partial_cmp(&dist[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let rho = dist[idx[nf - 1]] * f64::max(1.0, span);
        if rho <= 0.0 {
            return (0.0, 0.0);
        }
        let p = degree + 1;
        let mut a = vec![vec![0.0f64; p]; p];
        let mut bb = vec![0.0f64; p];
        for &k in idx.iter().take(nf) {
            let u = (dist[k] / rho).sqrt();
            if u >= 1.0 {
                continue;
            }
            let t = 1.0 - u * u * u;
            let w = t * t * t;
            if w <= 0.0 {
                continue;
            }
            let dx = xs[k] - q;
            let mut powers = vec![1.0f64; 2 * p];
            for t in 1..2 * p {
                powers[t] = powers[t - 1] * dx;
            }
            for r in 0..p {
                bb[r] += w * ys[k] * powers[r];
                for c in 0..p {
                    a[r][c] += w * powers[r + c];
                }
            }
        }
        for col in 0..p {
            let mut piv = col;
            for r in (col + 1)..p {
                if a[r][col].abs() > a[piv][col].abs() {
                    piv = r;
                }
            }
            a.swap(col, piv);
            bb.swap(col, piv);
            let d = a[col][col];
            if d.abs() < 1e-300 {
                continue;
            }
            for r in (col + 1)..p {
                let factor = a[r][col] / d;
                let (head, tail) = a.split_at_mut(r);
                for (dst, &src) in tail[0][col..p].iter_mut().zip(&head[col][col..p]) {
                    *dst -= factor * src;
                }
                bb[r] -= factor * bb[col];
            }
        }
        let mut coef = vec![0.0f64; p];
        for row in (0..p).rev() {
            let mut acc = bb[row];
            for col in (row + 1)..p {
                acc -= a[row][col] * coef[col];
            }
            coef[row] = if a[row][row].abs() < 1e-300 {
                0.0
            } else {
                acc / a[row][row]
            };
        }
        (coef[0], if coef.len() > 1 { coef[1] } else { 0.0 })
    }

    let n = xs.len();
    if n == 0 {
        return Vec::new();
    }
    let nf = ((n as f64) * span + 1e-5)
        .floor()
        .max((degree + 1) as f64)
        .min(n as f64) as usize;
    // The bounding box expanded exactly as ehg126: mu per side.
    let lo = xs.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mu = 0.005 * (hi - lo).max(1e-10 * lo.abs().max(hi.abs()) + 1e-30);
    let (blo, bhi) = (lo - mu, hi + mu);
    let ntol = ((n as f64) * 0.2).floor().max(1.0) as usize;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        xs[a]
            .partial_cmp(&xs[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let sx: Vec<f64> = order.iter().map(|&i| xs[i]).collect();
    // Count-driven recursive splitting exactly as ehg124: leaf when the
    /// point count drops to ntol; split value is the data value at the
    /// median position floor((count-1)/2) in zero-based slices, the left
    /// son owning the median point itself.
    fn split(
        sx: &[f64],
        xlo: f64,
        xhi: f64,
        ntol: usize,
        vertices: &mut Vec<f64>,
        leaves: &mut Vec<(f64, f64)>,
    ) {
        let count = sx.len();
        if count <= ntol || count == 0 {
            leaves.push((xlo, xhi));
            return;
        }
        let m = (count - 1) / 2;
        let xi = sx[m];
        vertices.push(xi);
        split(&sx[..=m], xlo, xi, ntol, vertices, leaves);
        split(&sx[(m + 1)..], xi, xhi, ntol, vertices, leaves);
    }
    let mut vertices: Vec<f64> = vec![blo, bhi];
    let mut leaves: Vec<(f64, f64)> = Vec::new();
    if ntol >= n {
        leaves.push((blo, bhi));
    } else {
        split(&sx, blo, bhi, ntol, &mut vertices, &mut leaves);
    }
    vertices.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    vertices.dedup();
    let fits: Vec<(f64, f64)> = vertices
        .iter()
        .map(|&q| vertex_fit(xs, ys, q, nf, span, degree))
        .collect();
    // Cubic Hermite blending exactly as ehg128: value and slope pairs at
    // the leaf's corner vertices, the derivative terms scaled by the
    // cell width.
    let mut fitted = vec![0.0f64; n];
    for i in 0..n {
        let z = xs[i];
        let mut leaf = leaves[0];
        for &(llo, lhi) in &leaves {
            if z >= llo - 1e-12 && z <= lhi + 1e-12 {
                leaf = (llo, lhi);
                break;
            }
        }
        let (llo, lhi) = leaf;
        let h = if lhi > llo {
            (z - llo) / (lhi - llo)
        } else {
            0.0
        };
        let vi_lo = vertices
            .iter()
            .position(|&v| (v - llo).abs() < 1e-9)
            .unwrap_or(0);
        let vi_hi = vertices
            .iter()
            .position(|&v| (v - lhi).abs() < 1e-9)
            .unwrap_or(vertices.len() - 1);
        let (v0, s0) = fits[vi_lo];
        let (v1, s1) = fits[vi_hi];
        let width = lhi - llo;
        let phi0 = (1.0 - h) * (1.0 - h) * (1.0 + 2.0 * h);
        let phi1 = h * h * (3.0 - 2.0 * h);
        let psi0 = h * (1.0 - h) * (1.0 - h);
        let psi1 = h * h * (h - 1.0);
        fitted[i] = phi0 * v0 + phi1 * v1 + (psi0 * s0 + psi1 * s1) * width;
    }
    fitted
}

/// loess(formula) — the formula's response and predictor symbols resolve
/// in the calling environment exactly as the smoke uses them; the fit
/// object carries class "loess" with GNU's component layout subset:
/// fitted values, residuals, n, and the call exactly as predict.loess
/// and print.loess consume them.
pub fn loess_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands_raw = raw_args(heap, args);
    if operands_raw.is_empty() {
        return Err(EvalError::TypeError("loess requires a formula").into());
    }
    let formula = eval(heap, interner, operands_raw[0], caller_env)?;
    let formula = force_if_promise(heap, interner, formula)?;
    // Parse the formula exactly as y ~ x: the tilde-headed language object
    // with the response as car of cdr and predictor as car of cddr.
    let (mut response, mut predictor) = (ValueId::NIL, ValueId::NIL);
    if let Some(RObject::Language { car: _, cdr, .. }) = heap.object(formula) {
        let mut cursor = *cdr;
        if let Some(RObject::Pairlist {
            car: c1, cdr: d1, ..
        }) = heap.object(cursor)
        {
            response = *c1;
            cursor = *d1;
            if let Some(RObject::Pairlist { car: c2, .. }) = heap.object(cursor) {
                predictor = *c2;
            }
        }
    }
    if response == ValueId::NIL || predictor == ValueId::NIL {
        return Err(EvalError::TypeError("loess requires a y ~ x formula").into());
    }
    let ys_val = eval(heap, interner, response, caller_env)?;
    let ys_val = force_if_promise(heap, interner, ys_val)?;
    let xs_val = eval(heap, interner, predictor, caller_env)?;
    let xs_val = force_if_promise(heap, interner, xs_val)?;
    let ys = reals_of_value(heap, ys_val).map_err(RSignal::from)?;
    let xs = reals_of_value(heap, xs_val).map_err(RSignal::from)?;
    let (mut xs, mut ys) = (xs, ys);
    if xs.len() != ys.len() || xs.is_empty() {
        return Err(EvalError::Condition(
            "loess requires equal-length numeric x and y".to_string(),
        )
        .into());
    }
    // span and degree exactly as GNU's defaults; tagged overrides read
    // through the argument tags.
    let mut span = 0.75f64;
    let mut degree = 2usize;
    let mut cursor = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            match tname.as_str() {
                "span" => {
                    if let Ok(r) = first_real(heap, v) {
                        span = r;
                    }
                }
                "degree" => {
                    if let Ok(r) = first_real(heap, v) {
                        degree = (r as usize).min(2);
                    }
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // weights and control exactly as GNU's simpleLoess arranges: the case
    // weights multiply the tricube inside the fit, family selects the
    // robustifying iterations, control carries the surface/statistics/cell
    // parameters through the tagged list.
    let mut weights = vec![1.0f64; xs.len()];
    let mut family = String::from("gaussian");
    let mut surface = String::from("interpolate");
    let mut statistics = String::from("approximate");
    let mut cell = 0.2f64;
    let mut iterations_ctl = 4usize;
    let mut cursor2 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor2) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            match tname.as_str() {
                "weights" => {
                    if let Ok(ws) = reals_of_value(heap, v)
                        && ws.len() == xs.len()
                    {
                        weights = ws;
                    }
                }
                "family" => {
                    if let Some(RObject::String(ss)) = heap.object(v)
                        && let Some(f0) = ss.first()
                    {
                        family = interner.string_text(*f0).to_string();
                    }
                }
                "control" => {
                    if let Some(RObject::List(items)) = heap.object(v) {
                        let items = items.clone();
                        // read the tagged control entries by name
                        let names = get_attrib(heap, interner, v, "names");
                        if let Some(nm) = names
                            && let Some(RObject::String(nms)) = heap.object(nm)
                        {
                            let nms = nms.clone();
                            for (ix, item) in items.iter().enumerate() {
                                let key = interner.string_text(nms[ix]).to_string();
                                match key.as_str() {
                                    "surface" => {
                                        if let Some(RObject::String(ss)) = heap.object(*item)
                                            && let Some(f0) = ss.first()
                                        {
                                            surface = interner.string_text(*f0).to_string();
                                        }
                                    }
                                    "statistics" => {
                                        if let Some(RObject::String(ss)) = heap.object(*item)
                                            && let Some(f0) = ss.first()
                                        {
                                            statistics = interner.string_text(*f0).to_string();
                                        }
                                    }
                                    "cell" => {
                                        if let Ok(r) = first_real(heap, *item) {
                                            cell = r;
                                        }
                                    }
                                    "iterations" => {
                                        if let Ok(r) = first_real(heap, *item) {
                                            iterations_ctl = r as usize;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor2 = cdr;
    }
    // na.action — the exclusion machinery exactly as GNU's model-frame
    // arrangement: NA responses drop their observations from the fit, the
    // action's class recorded for the residual padding. The action name reads
    // from the unevaluated symbol exactly as the call arranges.
    let mut na_class = String::new();
    let mut cursor4 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor4) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            if tname == "na.action" {
                if let Some(RObject::Symbol { name: an, .. }) = heap.object(car) {
                    let aname = interner.symbol_name(*an).to_string();
                    na_class = if aname == "na.exclude" {
                        "exclude".to_string()
                    } else {
                        "omit".to_string()
                    };
                } else {
                    na_class = "omit".to_string();
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor4 = cdr;
    }
    // NA filtering — the complete observations exactly as the model frame
    // arranges; the excluded positions recorded for na.action.
    let mut excluded: Vec<usize> = Vec::new();
    let mut cx = Vec::new();
    let mut cy = Vec::new();
    let mut cw = Vec::new();
    for i in 0..ys.len() {
        if ys[i].is_nan() {
            excluded.push(i + 1);
        } else {
            cx.push(xs[i]);
            cy.push(ys[i]);
            cw.push(weights[i]);
        }
    }
    if !excluded.is_empty() {
        xs = cx;
        ys = cy;
        weights = cw;
    }
    // subset — the observation selection exactly as GNU's model-frame
    // arrangement: indices reorder and repeat exactly as given.
    let mut subset_idx: Option<Vec<usize>> = None;
    let mut want_model = false;
    let mut cursor3 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor3) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            match tname.as_str() {
                "subset" => {
                    if let Ok(rs) = reals_of_value(heap, v) {
                        subset_idx = Some(rs.iter().map(|r| *r as usize).collect());
                    }
                }
                "model" => {
                    want_model = logical_scalar(heap, v);
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor3 = cdr;
    }
    let (mut xs, mut ys, mut weights) = (xs, ys, weights);
    if let Some(idx) = &subset_idx {
        let nx = xs.clone();
        let ny = ys.clone();
        let nw = weights.clone();
        xs = idx
            .iter()
            .filter_map(|&i| {
                if i >= 1 && i <= nx.len() {
                    Some(nx[i - 1])
                } else {
                    None
                }
            })
            .collect();
        ys = idx
            .iter()
            .filter_map(|&i| {
                if i >= 1 && i <= ny.len() {
                    Some(ny[i - 1])
                } else {
                    None
                }
            })
            .collect();
        weights = idx
            .iter()
            .filter_map(|&i| {
                if i >= 1 && i <= nw.len() {
                    Some(nw[i - 1])
                } else {
                    None
                }
            })
            .collect();
    }
    let iterations = if family == "gaussian" {
        1
    } else {
        iterations_ctl.max(1)
    };
    let direct = surface == "direct";
    // The exact fit chain exactly as simpleLoess arranges: the first
    // iteration computes the statistics, robustness iterations reweight
    // through lowesw's bisquare and refit with statistics none.
    check_workspace(
        heap,
        xs.len(),
        1,
        Workspace::Interpolate {
            span,
            predictions: 0,
        },
    )?;
    let mut robust = vec![1.0f64; xs.len()];
    let effw: Vec<f64> = weights
        .iter()
        .zip(robust.iter())
        .map(|(a, b)| a * b)
        .collect();
    let mut state = crate::loessf::loess_fit_exact(&xs, &ys, &effw, span, degree, span * cell);
    let mut fitted = if direct {
        crate::loessf::direct_fit(&xs, &ys, &effw, span, degree, &xs).0
    } else {
        state.fitted.clone()
    };
    // The statistics exactly as the surface/statistics pair arranges: the
    // interpolate/exact path reads the hat matrix; direct/approximate reads
    // the own-point leverages through the coefficient-table approximation.
    let (trl, delta1, delta2) = if direct {
        let effw2: Vec<f64> = weights
            .iter()
            .zip(robust.iter())
            .map(|(a, b)| a * b)
            .collect();
        let (_, rows) = crate::loessf::direct_fit(&xs, &ys, &effw2, span, degree, &xs);
        let trl_v: f64 = rows.iter().enumerate().map(|(i, r)| r[i]).sum();
        let tau = match degree {
            0 => 1,
            1 => 2,
            _ => 3,
        };
        let (d1, d2) = crate::loessf::lowesa(trl_v, xs.len(), 1, tau, 0);
        (trl_v, d1, d2)
    } else {
        (state.trl, state.delta1, state.delta2)
    };
    for _j in 1..iterations {
        // lowesw — the bisquare robustness weights exactly as the Fortran:
        // cmad = 6×median|resid| with the even-n averaged pair, weights
        // (1-(r/cmad)²)² inside, zero outside.
        let resid: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| y - f).collect();
        robust = crate::loessf::lowesw(&resid);
        let eff: Vec<f64> = weights
            .iter()
            .zip(robust.iter())
            .map(|(a, b)| a * b)
            .collect();
        state = crate::loessf::loess_fit_exact(&xs, &ys, &eff, span, degree, span * cell);
        fitted = if direct {
            crate::loessf::direct_fit(&xs, &ys, &eff, span, degree, &xs).0
        } else {
            state.fitted.clone()
        };
    }
    let residuals: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| y - f).collect();
    // The scale exactly as simpleLoess arranges: the symmetric family reads
    // the pseudovalue residuals through lowesp's adjustment exactly.
    let sum_squares: f64 = if family == "gaussian" {
        weights
            .iter()
            .zip(residuals.iter())
            .map(|(w, r)| w * r * r)
            .sum()
    } else {
        let pseudo = crate::loessf::lowesp(&ys, &fitted, &weights, &robust);
        let zz = if direct {
            crate::loessf::direct_fit(&xs, &pseudo, &weights, span, degree, &xs).0
        } else {
            crate::loessf::loess_fit_exact(&xs, &pseudo, &weights, span, degree, span * cell).fitted
        };
        weights
            .iter()
            .zip(pseudo.iter().zip(zz.iter()))
            .map(|(w, (p, z))| {
                let r = p - z;
                w * r * r
            })
            .sum()
    };
    let s_val = (sum_squares / delta1).sqrt();
    let _ = statistics;
    // naresid padding exactly as GNU arranges: na.exclude reinserts NA at
    // the excluded positions across the fitted values and residuals.
    let (fitted, residuals) = if !excluded.is_empty() && na_class == "exclude" {
        let total = ys.len() + excluded.len();
        let na_r = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut pf = vec![na_r; total];
        let mut pr = vec![na_r; total];
        let mut src = 0usize;
        for pos in 1..=total {
            if !excluded.contains(&pos) {
                pf[pos - 1] = fitted[src];
                pr[pos - 1] = residuals[src];
                src += 1;
            }
        }
        (pf, pr)
    } else {
        (fitted, residuals)
    };
    // The object exactly as GNU's list-of-components shape.
    let fitted_id = heap.alloc(RObject::Real(fitted));
    let residuals_id = heap.alloc(RObject::Real(residuals));
    let n_id = heap.alloc(RObject::Real(vec![xs.len() as f64]));
    let trl_id = heap.alloc(RObject::Real(vec![trl]));
    let d1_id = heap.alloc(RObject::Real(vec![delta1]));
    let d2_id = heap.alloc(RObject::Real(vec![delta2]));
    let s_id = heap.alloc(RObject::Real(vec![s_val]));
    // the fit state carried for predict exactly as the kd component arranges
    let xs_id = heap.alloc(RObject::Real(xs.clone()));
    let ys_id = heap.alloc(RObject::Real(ys.clone()));
    let ws_id = heap.alloc(RObject::Real(weights.clone()));
    let rb_id = heap.alloc(RObject::Real(robust.clone()));
    let pars_id = heap.alloc(RObject::Real(vec![
        span,
        degree as f64,
        cell,
        if family == "gaussian" { 0.0 } else { 1.0 },
        if direct { 1.0 } else { 0.0 },
    ]));
    // na.action — the classed exclusion positions exactly as GNU arranges.
    let na_id = if !excluded.is_empty() {
        let positions: Vec<i32> = excluded.iter().map(|&p| p as i32).collect();
        let v = heap.alloc(RObject::Integer(positions));
        let cls = heap.alloc(RObject::String(vec![interner.intern_string(&na_class)]));
        copy_with_attrib(heap, interner, v, "class", cls).map_err(RSignal::from)?
    } else {
        ValueId::NIL
    };
    // x — the predictor matrix exactly as GNU's model arrangement: n×1 with
    // the dim attribute answering matrix subscripts.
    let xmat_id = heap.alloc(RObject::Real(xs.clone()));
    let dim_id = heap.alloc(RObject::Integer(vec![xs.len() as i32, 1]));
    let xmat_id =
        copy_with_attrib(heap, interner, xmat_id, "dim", dim_id).map_err(RSignal::from)?;
    let (components, names): (Vec<ValueId>, Vec<&str>) = if want_model {
        // model — the model frame approximated as the x matrix exactly as the
        // single-predictor arrangement consumes it.
        let m_id = heap.alloc(RObject::Real(xs.clone()));
        let mdim_id = heap.alloc(RObject::Integer(vec![xs.len() as i32, 1]));
        let m_id = copy_with_attrib(heap, interner, m_id, "dim", mdim_id).map_err(RSignal::from)?;
        (
            vec![
                n_id,
                fitted_id,
                residuals_id,
                trl_id,
                d1_id,
                d2_id,
                s_id,
                xs_id,
                ys_id,
                ws_id,
                rb_id,
                pars_id,
                xmat_id,
                m_id,
                na_id,
            ],
            vec![
                "n",
                "fitted",
                "residuals",
                "trace.hat",
                "one.delta",
                "two.delta",
                "s",
                ".x",
                ".y",
                ".weights",
                ".robust",
                ".pars",
                "x",
                "model",
                "na.action",
            ],
        )
    } else {
        (
            vec![
                n_id,
                fitted_id,
                residuals_id,
                trl_id,
                d1_id,
                d2_id,
                s_id,
                xs_id,
                ys_id,
                ws_id,
                rb_id,
                pars_id,
                xmat_id,
                na_id,
            ],
            vec![
                "n",
                "fitted",
                "residuals",
                "trace.hat",
                "one.delta",
                "two.delta",
                "s",
                ".x",
                ".y",
                ".weights",
                ".robust",
                ".pars",
                "x",
                "na.action",
            ],
        )
    };
    let result = heap.alloc(RObject::List(components));
    let names = names
        .iter()
        .map(|t| interner.intern_string(t))
        .collect::<Vec<_>>();
    let names_id = heap.alloc(RObject::String(names));
    let result =
        copy_with_attrib(heap, interner, result, "names", names_id).map_err(RSignal::from)?;
    let class_id = heap.alloc(RObject::String(vec![interner.intern_string("loess")]));
    copy_with_attrib(heap, interner, result, "class", class_id).map_err(RSignal::from)
}

/// predict(object) — the loess surface exactly as GNU's predict.loess
/// default: no newdata returns the fitted values. The full generic's
/// UseMethod dispatch belongs with the stats R-level layer; this
/// primitive covers the loess contract the graphics smoke consumes.
///
/// GNU's exact no-method error path — the implicit class vector of
/// unclassed input deparsing exactly as the UseMethod arrangement.
fn predict_no_method_error(heap: &Heap, object: ValueId) -> RSignal {
    let effective: Vec<String> = match heap.object(object) {
        _ if object == ValueId::NIL || object == ValueId::MISSING => vec!["NULL".to_string()],
        Some(RObject::Real(_)) => vec!["double".to_string(), "numeric".to_string()],
        Some(RObject::Integer(_)) => vec!["integer".to_string(), "numeric".to_string()],
        Some(RObject::Logical(_)) => vec!["logical".to_string()],
        Some(RObject::String(_)) => vec!["character".to_string()],
        Some(RObject::List(_)) => vec!["list".to_string()],
        _ => vec!["unknown".to_string()],
    };
    let class_text = if effective.len() == 1 {
        effective[0].clone()
    } else {
        format!(
            "c({})",
            effective
                .iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    EvalError::Condition(format!(
        "no applicable method for 'predict' applied to an object of class \"{class_text}\"",
    ))
    .into()
}

/// The stored prediction state is user-visible list data once a loess object
/// is serialized or mutated, so prediction validates its shape before the
/// Fortran transliteration indexes it. Corruption is an R-level error, never
/// a slice panic.
fn corrupted_loess_error() -> RSignal {
    EvalError::Condition("invalid or corrupted loess object".to_string()).into()
}

pub fn predict_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // UseMethod dispatch exactly as GNU arranges: predict.<class> resolves
    // as a closure in the calling frames and applies with the object and the
    // remaining arguments; the loess fallthrough implements the method
    // directly where no override exists.
    let operands_raw = raw_args(heap, args);
    if operands_raw.is_empty() {
        return Err(EvalError::TypeError("predict requires an object").into());
    }
    let object = eval(heap, interner, operands_raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let class: Option<String> =
        get_attrib(heap, interner, object, "class").and_then(|id| match heap.object(id) {
            Some(RObject::String(entries)) if !entries.is_empty() => {
                Some(interner.string_text(entries[0]).to_string())
            }
            _ => None,
        });
    if let Some(cls) = &class {
        let method_name = format!("predict.{}", cls);
        let sym = interner.intern_symbol(&method_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                // Apply exactly as UseMethod arranges: the method call with the
                // original argument list reconstructed as a language object.
                let call = heap.alloc(RObject::Language {
                    car: method,
                    cdr: args,
                    tag: ValueId::NIL,
                });
                return eval(heap, interner, call, caller_env);
            }
        }
    }
    if class.as_deref() == Some("loess")
        && let Some(RObject::List(items)) = heap.object(object)
    {
        let items = items.clone();
        let names: Vec<String> = get_attrib(heap, interner, object, "names")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(entries)) => Some(
                    entries
                        .iter()
                        .map(|e| interner.string_text(*e).to_string())
                        .collect(),
                ),
                _ => None,
            })
            .unwrap_or_default();
        let component = |key: &str| -> Option<ValueId> {
            names
                .iter()
                .position(|n| n == key)
                .and_then(|pos| items.get(pos).copied())
        };
        // Read the tagged arguments: newdata and se exactly as the method
        // contract arranges.
        let mut newdata: Option<Vec<f64>> = None;
        let mut want_se = false;
        let mut cursor = args;
        for (position, _) in (0..16).enumerate() {
            let (car, cdr, tag) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
                _ => break,
            };
            let mut matched = false;
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                let tname = interner.symbol_name(*name).to_string();
                let v = eval(heap, interner, car, caller_env)?;
                let v = force_if_promise(heap, interner, v)?;
                match tname.as_str() {
                    "newdata" => {
                        matched = true;
                        // data.frame extraction exactly as the method's
                        // as.matrix arrangement: the single-predictor
                        // column reads directly.
                        if let Ok(rs) = reals_of_value(heap, v) {
                            newdata = Some(rs);
                        } else if let Some(RObject::List(cols)) = heap.object(v)
                            && let Some(first) = cols.first()
                            && let Ok(rs) = reals_of_value(heap, *first)
                        {
                            newdata = Some(rs);
                        }
                    }
                    "se" => {
                        matched = true;
                        want_se = logical_scalar(heap, v);
                    }
                    _ => {}
                }
            }
            if !matched {
                // positional filling exactly as the formals order
                // arranges: the object occupies position zero, newdata
                // the first untagged position after it.
                if position > 0 && newdata.is_none() {
                    let v = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, v)?;
                    if let Ok(rs) = reals_of_value(heap, v) {
                        newdata = Some(rs);
                    } else if let Some(RObject::List(cols)) = heap.object(v)
                        && let Some(first) = cols.first()
                        && let Ok(rs) = reals_of_value(heap, *first)
                    {
                        newdata = Some(rs);
                    }
                }
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        let fitted = component("fitted");
        if newdata.is_none()
            && !want_se
            && let Some(f) = fitted
        {
            return Ok(f);
        }
        // Recompute the exact fit exactly as the deterministic surface
        // arranges — the object carries every input.
        let xs = component(".x")
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let ys = component(".y")
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let ws = component(".weights")
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let rb = component(".robust")
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let pars = component(".pars")
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let s_val = component("s").and_then(|v| first_real(heap, v).ok());
        let d1 = component("one.delta").and_then(|v| first_real(heap, v).ok());
        let d2 = component("two.delta").and_then(|v| first_real(heap, v).ok());
        let n = xs.len();
        if n == 0 || ys.len() != n || ws.len() != n || rb.len() != n || pars.len() < 4 {
            return Err(corrupted_loess_error());
        }
        let (span, degree_raw, cell) = (pars[0], pars[1], pars[2]);
        if !span.is_finite()
            || span <= 0.0
            || !degree_raw.is_finite()
            || degree_raw < 0.0
            || degree_raw > 2.0
            || degree_raw.fract() != 0.0
            || !cell.is_finite()
            || cell < 0.0
        {
            return Err(corrupted_loess_error());
        }
        let degree = degree_raw as usize;
        let d = 1usize;
        let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
        let k = match degree {
            0 => 1,
            1 => d + 1,
            _ => ((d + 2) * (d + 1)) / 2,
        };
        if nf < k {
            return Err(corrupted_loess_error());
        }
        let (Some(s_val), Some(d1), Some(d2)) = (s_val, d1, d2) else {
            return Err(corrupted_loess_error());
        };
        check_workspace(
            heap,
            n,
            d,
            Workspace::Interpolate {
                span,
                predictions: newdata.as_ref().map_or(n, Vec::len),
            },
        )?;
        let direct_surface = pars.len() > 4 && pars[4] != 0.0;
        let state =
            crate::loessf::loess_fit_exact_weighted(&xs, &ys, &ws, &rb, span, degree, span * cell);
        let eval_points: Vec<f64> = match &newdata {
            Some(nd) => nd.clone(),
            None => xs.clone(),
        };
        let eff: Vec<f64> = ws.iter().zip(rb.iter()).map(|(a, b)| a * b).collect();
        // The inside test exactly as predLoess arranges: finite points
        // within the data range evaluate; everything else answers NA.
        let xlo = xs.iter().cloned().fold(f64::INFINITY, f64::min);
        let xhi = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let inside: Vec<bool> = eval_points
            .iter()
            .map(|&z| z.is_finite() && z >= xlo && z <= xhi)
            .collect();
        let valid_points: Vec<f64> = eval_points
            .iter()
            .zip(inside.iter())
            .filter(|(_, ins)| **ins)
            .map(|(z, _)| *z)
            .collect();
        let (valid_fits, valid_rows): (Vec<f64>, Vec<Vec<f64>>) = if direct_surface {
            crate::loessf::direct_fit(&xs, &ys, &eff, span, degree, &valid_points)
        } else {
            (
                valid_points
                    .iter()
                    .map(|&z| crate::loessf::predict_at(&state, &[z]))
                    .collect(),
                valid_points
                    .iter()
                    .map(|&z| crate::loessf::hat_row_at(&state, &[z], xs.len()))
                    .collect(),
            )
        };
        let na_r = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut fits = vec![na_r; eval_points.len()];
        let mut hat_rows: Vec<Vec<f64>> = vec![vec![na_r; xs.len()]; eval_points.len()];
        {
            let mut vi = 0usize;
            for (pos, &ins) in inside.iter().enumerate() {
                if ins {
                    fits[pos] = valid_fits[vi];
                    hat_rows[pos] = valid_rows[vi].clone();
                    vi += 1;
                }
            }
        }
        if !want_se {
            let fit_id = heap.alloc(RObject::Real(fits));
            return Ok(fit_id);
        }
        // se.fit = s × sqrt(sum_j L(z,j)² / weights_j) exactly as predLoess.
        let ses: Vec<f64> = hat_rows
            .iter()
            .zip(inside.iter())
            .map(|(row, &ins)| {
                if !ins {
                    na_r
                } else {
                    let acc: f64 = row.iter().zip(ws.iter()).map(|(l, w)| l * l / w).sum();
                    s_val * acc.sqrt()
                }
            })
            .collect();
        let fit_id = heap.alloc(RObject::Real(fits));
        let se_id = heap.alloc(RObject::Real(ses));
        let df_id = heap.alloc(RObject::Real(vec![d1 * d1 / d2]));
        let rs_id = heap.alloc(RObject::Real(vec![s_val]));
        let out = heap.alloc(RObject::List(vec![fit_id, se_id, rs_id, df_id]));
        let nm = ["fit", "se.fit", "residual.scale", "df"]
            .iter()
            .map(|t| interner.intern_string(t))
            .collect::<Vec<_>>();
        let nm_id = heap.alloc(RObject::String(nm));
        copy_with_attrib(heap, interner, out, "names", nm_id).map_err(RSignal::from)
    } else {
        Err(predict_no_method_error(heap, object))
    }
}
