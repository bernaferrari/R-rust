//! Iterative proportional fitting of contingency tables (AS 51).

use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, first_real, named_list, reals_of_value};

const BAD_INPUT: &str = "incorrect specification of 'table' or 'start'";

struct Margin {
    // For each retained axis: input stride, extent, marginal stride.
    axes: Vec<(usize, usize, usize)>,
    observed: Vec<f64>,
}

impl Margin {
    fn cell(&self, i: usize) -> usize {
        self.axes
            .iter()
            .map(|&(stride, n, dest)| (i / stride % n) * dest)
            .sum()
    }
}

struct Fit {
    cells: Vec<f64>,
    deviations: Vec<f64>,
    converged: bool,
}

fn fit(
    dims: &[usize],
    margins: &[Vec<usize>],
    observed: &[f64],
    mut cells: Vec<f64>,
    eps: f64,
    iter: usize,
) -> Result<Fit, &'static str> {
    if dims.is_empty() {
        return Err("no variables");
    }
    let mut strides = Vec::with_capacity(dims.len());
    let mut size = 1_usize;
    for &n in dims {
        strides.push(size);
        size = size.checked_mul(n).ok_or(BAD_INPUT)?;
    }
    if size == 0
        || size != observed.len()
        || size != cells.len()
        || iter == 0
        || !eps.is_finite()
        || observed
            .iter()
            .chain(&cells)
            .any(|&x| !x.is_finite() || x < 0.)
    {
        return Err(BAD_INPUT);
    }
    let start_total: f64 = cells.iter().sum();
    if start_total == 0.0 {
        return Err(BAD_INPUT);
    }
    let scale = observed.iter().sum::<f64>() / start_total;
    for x in &mut cells {
        *x *= scale;
    }
    let mut work = Vec::new();
    let mut specs = Vec::new();
    for spec in margins.iter().take_while(|m| !m.is_empty()) {
        let mut n = 1;
        let mut axes = Vec::with_capacity(spec.len());
        for (j, &axis) in spec.iter().enumerate() {
            if axis >= dims.len() || spec[..j].contains(&axis) {
                return Err("this should not happen");
            }
            axes.push((strides[axis], dims[axis], n));
            n *= dims[axis]; // Distinct axes of a checked table extent.
        }
        let mut margin = Margin {
            axes,
            observed: vec![0.; n],
        };
        for (i, &v) in observed.iter().enumerate() {
            let j = margin.cell(i);
            margin.observed[j] += v;
        }
        if work.len() < n {
            work.resize(n, 0.);
        }
        specs.push(margin);
    }
    let mut deviations = Vec::new();
    let mut converged = specs.is_empty();
    if !converged {
        for _ in 0..iter {
            let mut maxdev: f64 = 0.;
            for m in &specs {
                let totals = &mut work[..m.observed.len()];
                totals.fill(0.);
                for (i, &x) in cells.iter().enumerate() {
                    totals[m.cell(i)] += x;
                }
                // Compare before each adjustment, not at the end of the cycle.
                for (&target, &current) in m.observed.iter().zip(totals.iter()) {
                    maxdev = maxdev.max((target - current).abs());
                }
                for (i, x) in cells.iter_mut().enumerate() {
                    let j = m.cell(i);
                    *x = if totals[j] == 0. {
                        0.
                    } else {
                        *x * m.observed[j] / totals[j]
                    };
                }
            }
            deviations.push(maxdev);
            if maxdev < eps {
                converged = true;
                break;
            }
        }
    }
    Ok(Fit {
        cells,
        deviations,
        converged,
    })
}

/// Input axes are one-based. The R wrapper handles margin names and result attributes.
pub fn primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, args, env, 6)?;
    let dims = match heap.object(v[0]) {
        Some(RObject::Integer(d)) => d
            .iter()
            .map(|&n| usize::try_from(n))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| EvalError::TypeError(BAD_INPUT))?,
        _ => return Err(EvalError::TypeError(BAD_INPUT).into()),
    };
    let Some(RObject::List(items)) = heap.object(v[1]) else {
        return Err(EvalError::TypeError("expected a list of margins").into());
    };
    let mut margins = Vec::with_capacity(items.len());
    for &item in items {
        let axes = reals_of_value(heap, item)?;
        let mut margin = Vec::with_capacity(axes.len());
        for a in axes {
            if !a.is_finite() || a < 1. || a > dims.len() as f64 {
                return Err(EvalError::TypeError("invalid margin").into());
            }
            margin.push(a as usize - 1);
        }
        margins.push(margin);
    }
    let obs = reals_of_value(heap, v[2])?;
    let start = reals_of_value(heap, v[3])?;
    let eps = first_real(heap, v[4])?;
    let iter = first_real(heap, v[5])?;
    if !iter.is_finite() || iter < 1. || iter > i32::MAX as f64 {
        return Err(EvalError::TypeError(BAD_INPUT).into());
    }
    let result =
        fit(&dims, &margins, &obs, start, eps, iter as usize).map_err(EvalError::TypeError)?;
    let nlast = heap.alloc(RObject::Integer(vec![result.deviations.len() as i32]));
    let dev = heap.alloc(RObject::Real(result.deviations));
    let cells = heap.alloc(RObject::Real(result.cells));
    let ok = heap.alloc(RObject::Logical(vec![i32::from(result.converged)]));
    named_list(
        heap,
        interner,
        vec![
            ("fit", cells),
            ("dev", dev),
            ("nlast", nlast),
            ("converged", ok),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn overlapping_margins_follow_column_major_axes() {
        let obs = [2., 0., 1., 4., 3., 7., 8., 5.];
        let fit = fit(
            &[2, 2, 2],
            &[vec![1, 0], vec![1, 2]],
            &obs,
            vec![1.; 8],
            0.1,
            20,
        )
        .unwrap();
        let expected = [5. / 6., 7. / 6., 2.5, 2.5, 25. / 6., 35. / 6., 6.5, 6.5];
        assert!(fit.converged);
        for (x, y) in fit.cells.iter().zip(expected) {
            assert!((x - y).abs() < 1e-12);
        }
    }
}
