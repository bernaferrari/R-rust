//! GNU R stats/src/swilk.c, AS 181 and AS R94 (Royal Statistical Society,
//! 1982, 1995, R Core Team 2000–2016). The stats wrapper sorts complete
//! observations and rescales a small range before calling this routine.
use super::*;
use r_math::dist::normal::{pnorm5_inner, qnorm5_inner};
use r_stats::blas_madd;

// AS 181.2, in ascending coefficient order.
fn poly(c: &[f64], x: f64) -> f64 {
    let mut p = 0.0;
    for &term in c[1..].iter().rev() {
        p = (p + term) * x;
    }
    c[0] + p
}

fn coefficients(n: usize) -> Vec<f64> {
    if n == 3 {
        return vec![70_710_678.0 / 100_000_000.0];
    }
    let mut a = Vec::with_capacity(n / 2);
    let mut sum = 0.0;
    for i in 1..=n / 2 {
        let z = qnorm5_inner(
            (i as f64 - 0.375) / (n as f64 + 0.25),
            0.0,
            1.0,
            true,
            false,
        );
        sum = blas_madd(z, z, sum);
        a.push(z);
    }
    sum *= 2.0;
    let norm = sum.sqrt();
    let r = 1.0 / (n as f64).sqrt();
    let first = poly(&[0., 0.221157, -0.147981, -2.07119, 4.434685, -2.706056], r) - a[0] / norm;
    let mut raw = sum - 2.0 * (a[0] * a[0]);
    let mut adjusted = 1.0 - 2.0 * (first * first);
    a[0] = first;
    let start = if n > 5 {
        let second = -a[1] / norm
            + poly(
                &[0., 0.042981, -0.293762, -1.752461, 5.682633, -3.582633],
                r,
            );
        raw -= 2.0 * (a[1] * a[1]);
        adjusted -= 2.0 * (second * second);
        a[1] = second;
        2
    } else {
        1
    };
    let divisor = -(raw / adjusted).sqrt();
    for v in &mut a[start..] {
        *v /= divisor;
    }
    a
}

fn significance(n: usize, w: f64, complement: f64) -> f64 {
    if n == 3 {
        // AS R94 uses rounded decimal coefficients for 6/pi and pi/3.
        // Keep that rounding, including the clamp for nearly tied samples.
        const SIX_OVER_PI: f64 = 190_985_931_710_274.0 / 1e14;
        const PI_OVER_THREE: f64 = 104_719_755_119_660.0 / 1e14;
        let p = SIX_OVER_PI * (w.sqrt().asin() - PI_OVER_THREE);
        return if p < 0.0 { 0.0 } else { p };
    }
    let mut y = complement.ln();
    let n = n as f64;
    let (mean, log_sd) = if n <= 11.0 {
        let gamma = poly(&[-2.273, 0.459], n);
        if y >= gamma {
            return 1e-99;
        }
        y = -(gamma - y).ln();
        (
            poly(&[0.544, -0.39978, 0.025054, -6.714e-4], n),
            poly(&[1.3822, -0.77857, 0.062767, -0.0020322], n),
        )
    } else {
        let l = n.ln();
        (
            poly(&[-1.5861, -0.31082, -0.083751, 0.0038915], l),
            poly(&[-0.4803, -0.082676, 0.0030302], l),
        )
    };
    pnorm5_inner(y, mean, log_sd.exp(), false, false)
}

pub(in crate::primitives) fn swilk(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller: ValueId,
) -> EvalResult {
    arity(values, 1, "SWilk")?;
    let n = r_core::prim::vector_length(heap, values[0]).unwrap_or(0);
    let fault = |code| EvalError::Condition(format!("ifault={code}. This should not happen"));
    if n < 3 {
        return Err(fault(1).into());
    }
    if n > 5000 {
        return Err(fault(2).into());
    }
    heap.check_allocation(n + n / 2 + 2, size_of::<f64>())?;
    let roots = heap.eval.eval_roots.frame();
    let value = roots.protect(r_core::prim::materialize_operand(heap, values[0])?);
    let value = if matches!(heap.object(value), Some(RObject::Real(_))) {
        value
    } else {
        roots.protect(coercion::coerce_double(
            heap,
            interner,
            value,
            Some(caller),
        )?)
    };
    let Some(RObject::Real(x)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid numeric input").into());
    };
    if x.len() != n {
        return Err(fault(1).into());
    }
    let range = x[n - 1] - x[0];
    if range < 1e-19 {
        return Err(fault(6).into());
    }
    let a = coefficients(n);
    let score = |i: usize| {
        let j = n - 1 - i;
        match i.cmp(&j) {
            std::cmp::Ordering::Less => -a[i],
            std::cmp::Ordering::Equal => 0.0,
            std::cmp::Ordering::Greater => a[j],
        }
    };
    let mut sx = 0.0;
    let mut sa = 0.0;
    for (i, &v) in x.iter().enumerate() {
        sx += v / range;
        sa += score(i);
    }
    sx /= n as f64;
    sa /= n as f64;
    let (mut ssx, mut ssa, mut sax) = (0.0, 0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let xi = v / range - sx;
        let ai = score(i) - sa;
        ssa = blas_madd(ai, ai, ssa);
        ssx = blas_madd(xi, xi, ssx);
        sax = blas_madd(ai, xi, sax);
    }
    // Compute 1-W directly to avoid cancellation for nearly normal samples.
    let norm = (ssa * ssx).sqrt();
    let complement = (norm - sax) * (norm + sax) / (ssa * ssx);
    let w = 1.0 - complement;
    let p = significance(n, w, complement);
    Ok(heap.alloc(RObject::Real(vec![w, p])))
}
