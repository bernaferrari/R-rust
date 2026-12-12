//! Brent minimization and root finding from stats/src/optimize.c and
//! stats/src/zeroin.c. Both callbacks accept real or integer scalars.
//! The public R wrappers evaluate the objective again at the solution.
use super::*;
use r_stats::blas_madd;

pub(in crate::primitives) fn minimize(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [f, lower, upper, tol] = arguments(values, "do_fmin")?;
    let (lower, upper) = interval(heap, names, f, lower, upper, env)?;
    let tol = tolerance(heap, names, tol, env)?;
    let x = brent(lower, upper, tol, |x| {
        trial(
            heap,
            names,
            env,
            f,
            x,
            "invalid function value in 'optimize'",
        )
    })?;
    Ok(heap.alloc(RObject::Real(vec![x])))
}

pub(in crate::primitives) fn root(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [f, lower, upper, f_lower, f_upper, tol, maxiter] = arguments(values, "zeroin2")?;
    let (lower, upper) = interval(heap, names, f, lower, upper, env)?;
    let fa = real_arg(heap, names, f_lower, env)?;
    if r_core::object::is_na_real(fa) {
        return Err(EvalError::TypeError("NA value for 'f.lower' is not allowed").into());
    }
    let fb = real_arg(heap, names, f_upper, env)?;
    if r_core::object::is_na_real(fb) {
        return Err(EvalError::TypeError("NA value for 'f.upper' is not allowed").into());
    }
    let tol = tolerance(heap, names, tol, env)?;
    let maxiter = integer_arg(heap, names, maxiter, env)?;
    if maxiter <= 0 {
        return Err(EvalError::TypeError("'maxiter' must be positive").into());
    }
    let a = Point { x: lower, y: fa };
    let b = Point { x: upper, y: fb };
    let result = zeroin(a, b, tol, maxiter, |x| {
        trial(heap, names, env, f, x, "invalid function value in 'zeroin'")
    })?;
    Ok(heap.alloc(RObject::Real(result.to_vec())))
}

fn interval(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    f: ValueId,
    lower: ValueId,
    upper: ValueId,
    env: ValueId,
) -> Result<(f64, f64), RSignal> {
    if !matches!(
        heap.object(f),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(EvalError::TypeError("attempt to minimize non-function").into());
    }
    let lower = real_arg(heap, names, lower, env)?;
    if !lower.is_finite() {
        return Err(EvalError::TypeError("invalid 'xmin' value").into());
    }
    let upper = real_arg(heap, names, upper, env)?;
    if !upper.is_finite() {
        return Err(EvalError::TypeError("invalid 'xmax' value").into());
    }
    if lower >= upper {
        return Err(EvalError::TypeError("'xmin' not less than 'xmax'").into());
    }
    Ok((lower, upper))
}

fn tolerance(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    tol: ValueId,
    env: ValueId,
) -> Result<f64, RSignal> {
    let tol = real_arg(heap, names, tol, env)?;
    if !tol.is_finite() || tol <= 0. {
        return Err(EvalError::TypeError("invalid 'tol' value").into());
    }
    Ok(tol)
}

// .External2 roots the callback and caller for the entire search.
// Release each trial call and result before allocating the next.
fn trial(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    f: ValueId,
    x: f64,
    invalid: &'static str,
) -> Result<f64, RSignal> {
    heap.check_numerical_limits()?;
    let roots = heap.eval.eval_roots.frame();
    let arg = roots.protect(heap.alloc(RObject::Real(vec![x])));
    let cell = roots.protect(heap.alloc(RObject::Pairlist {
        car: arg,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let call = roots.protect(heap.alloc(RObject::Language {
        car: f,
        cdr: cell,
        tag: ValueId::NIL,
    }));
    let result = roots.protect(eval(heap, names, call, env)?);
    let invalid = EvalError::TypeError(invalid);
    if vector_length(heap, result) != Some(1) {
        return Err(invalid.into());
    }
    let (warning, fallback) = match r_core::prim::type_name(heap, result) {
        "integer" => {
            let n = heap
                .object(result)
                .and_then(|v| int_elt(v, 0))
                .ok_or(invalid)?;
            if n != r_core::object::NA_INTEGER {
                return Ok(f64::from(n));
            }
            ("NA replaced by maximum positive value", f64::MAX)
        }
        "double" => {
            let y = first_real(heap, result)?;
            if y.is_finite() {
                return Ok(y);
            }
            if y.is_nan() {
                ("NA/NaN replaced by maximum positive value", f64::MAX)
            } else if y.is_sign_negative() {
                ("-Inf replaced by maximally negative value", -f64::MAX)
            } else {
                ("Inf replaced by maximum positive value", f64::MAX)
            }
        }
        _ => return Err(invalid.into()),
    };
    signal_warning(heap, names, warning, env)?;
    Ok(fallback)
}

// Use the reference arithmetic order for finite intermediates. When an
// extreme bracket overflows b-a, interpolate the endpoints separately.
fn brent(
    mut a: f64,
    mut b: f64,
    tol: f64,
    mut f: impl FnMut(f64) -> Result<f64, RSignal>,
) -> Result<f64, RSignal> {
    let golden = (3. - 5_f64.sqrt()) * 0.5;
    let mut x = if (b - a).is_finite() {
        blas_madd(golden, b - a, a)
    } else {
        (1. - golden) * a + golden * b
    };
    let (mut w, mut v) = (x, x);
    let (mut d, mut e) = (0_f64, 0_f64);
    let mut fx = f(x)?;
    let (mut fw, mut fv) = (fx, fx);

    loop {
        let midpoint = a.midpoint(b);
        let step = blas_madd(f64::EPSILON.sqrt(), x.abs(), tol / 3.);
        let twice = 2. * step;
        if (x - midpoint).abs() <= blas_madd(-0.5, b - a, twice) {
            return Ok(x);
        }
        let (mut p, mut q, mut previous) = (0., 0., 0.);
        if e.abs() > step {
            let r = (x - w) * (fx - fv);
            q = (x - v) * (fx - fw);
            p = blas_madd(x - v, q, -(x - w) * r);
            q = 2. * (q - r);
            if q > 0. {
                p = -p;
            } else {
                q = -q;
            }
            previous = e;
            e = d;
        }
        // Accept a parabolic step only when it is bounded and improves
        // on the previous step. Otherwise use the longer subinterval.
        if !p.is_finite()
            || !q.is_finite()
            || p.abs() >= (q * 0.5 * previous).abs()
            || p <= q * (a - x)
            || p >= q * (b - x)
        {
            let end = if x < midpoint { b } else { a };
            e = end - x;
            d = if e.is_finite() {
                golden * e
            } else {
                golden * end - golden * x
            };
        } else {
            d = p / q;
            let u = x + d;
            if u - a < twice || b - u < twice {
                d = if x >= midpoint { -step } else { step };
            }
        }
        let u = x + if d.abs() >= step {
            d
        } else if d > 0. {
            step
        } else {
            -step
        };
        // A subnormal tol can underflow to zero, leaving no distinct
        // representable trial point. Do not spin on a stationary bracket.
        if u == x {
            return Ok(x);
        }
        let fu = f(u)?;
        if fu <= fx {
            if u < x {
                b = x;
            } else {
                a = x;
            }
            (v, fv, w, fw, x, fx) = (w, fw, x, fx, u, fu);
        } else {
            if u < x {
                a = u;
            } else {
                b = u;
            }
            if fu <= fw || w == x {
                (v, fv, w, fw) = (w, fw, u, fu);
            } else if fu <= fv || v == x || v == w {
                (v, fv) = (u, fu);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

// R_zeroin2: b is the current estimate, c the bracketing point and a
// the previous estimate. Reuse both endpoint values supplied by R.
fn zeroin(
    mut a: Point,
    mut b: Point,
    tol: f64,
    maxiter: i32,
    mut f: impl FnMut(f64) -> Result<f64, RSignal>,
) -> Result<[f64; 3], RSignal> {
    if a.y == 0. {
        return Ok([a.x, 0., 0.]);
    }
    if b.y == 0. {
        return Ok([b.x, 0., 0.]);
    }
    let mut c = a;
    // The initial convergence check is iteration zero. Inclusive bounds
    // avoid overflowing when maxiter is the largest representable integer.
    for i in 0..=maxiter {
        let previous = b.x - a.x;
        if c.y.abs() < b.y.abs() {
            // Deliberately keep the old b as both a and c. This is the
            // two-point (secant) case, not a three-way rotation.
            (a, b, c) = (b, c, b);
        }
        let tolerance = blas_madd(2. * f64::EPSILON, b.x.abs(), tol * 0.5);
        let width = c.x - b.x;
        let mut step = if width.is_finite() {
            width * 0.5
        } else {
            c.x * 0.5 - b.x * 0.5
        };
        if step.abs() <= tolerance || b.y == 0. {
            return Ok([b.x, f64::from(i), width.abs()]);
        }
        if previous.abs() >= tolerance && a.y.abs() > b.y.abs() {
            let ratio = b.y / a.y;
            let (mut p, mut q) = if a.x == c.x {
                (width * ratio, 1. - ratio)
            } else {
                // Inverse quadratic interpolation. Keep the same grouping
                // and contraction policy as the pinned stats kernels.
                let ac = a.y / c.y;
                let bc = b.y / c.y;
                (
                    ratio * blas_madd(width * ac, ac - bc, -(b.x - a.x) * (bc - 1.)),
                    (ac - 1.) * (bc - 1.) * (ratio - 1.),
                )
            };
            if p > 0. {
                q = -q;
            } else {
                p = -p;
            }
            if p < blas_madd(0.75 * width, q, -(tolerance * q).abs() * 0.5)
                && p < (previous * q * 0.5).abs()
            {
                step = p / q;
            }
        }
        if step.abs() < tolerance {
            step = if step > 0. { tolerance } else { -tolerance };
        }
        a = b;
        b.x += step;
        b.y = f(b.x)?;
        if (b.y > 0. && c.y > 0.) || (b.y < 0. && c.y < 0.) {
            c = a;
        }
    }
    Ok([b.x, -1., (c.x - b.x).abs()])
}
