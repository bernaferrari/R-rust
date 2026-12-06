//! GNU splines package native kernels.
//!
//! This is a direct safe-Rust transliteration of GNU R's
//! `src/library/splines/src/splines.c`: Schumacher/de Boor cursor placement,
//! the fast basis recurrence, and the slower derivative recurrence. The
//! floating-point statement order is deliberately preserved; these routines
//! feed splineDesign/interpSpline, whose downstream linear algebra is sensitive
//! to the exact bits of the basis matrix.

use super::*;

struct SplineState<'a> {
    order: usize,
    ordm1: usize,
    nknots: usize,
    curs: isize,
    boundary: bool,
    ldel: Vec<f64>,
    rdel: Vec<f64>,
    knots: &'a [f64],
    a: Vec<f64>,
}

impl<'a> SplineState<'a> {
    fn new(knots: &'a [f64], order: usize) -> Self {
        let ordm1 = order.saturating_sub(1);
        Self {
            order,
            ordm1,
            nknots: knots.len(),
            curs: -1,
            boundary: false,
            ldel: vec![0.0; ordm1],
            rdel: vec![0.0; ordm1],
            knots,
            a: vec![0.0; order],
        }
    }

    /// Set `curs` to the index of the first knot position greater than x,
    /// with GNU's special right-boundary case. The original implementation
    /// deliberately rescans the entire knot vector rather than relying on
    /// sorted x values.
    fn set_cursor(&mut self, x: f64) -> isize {
        self.curs = -1;
        self.boundary = false;
        for (i, &knot) in self.knots.iter().enumerate() {
            if knot >= x {
                self.curs = i as isize;
            }
            if knot > x {
                break;
            }
        }
        if self.curs > self.nknots as isize - self.order as isize {
            let last_legit = self.nknots as isize - self.order as isize;
            if last_legit >= 0 && x == self.knots[last_legit as usize] {
                self.boundary = true;
                self.curs = last_legit;
            }
        }
        self.curs
    }

    fn diff_table(&mut self, x: f64, ndiff: usize) {
        for i in 0..ndiff {
            let right = self.curs + i as isize;
            let left = self.curs - (i as isize + 1);
            self.rdel[i] = self.knots[right as usize] - x;
            self.ldel[i] = x - self.knots[left as usize];
        }
    }

    /// Fast evaluation of the nonzero basis functions, statement-for-
    /// statement GNU's basis_funcs including its zero-denominator branch.
    fn basis_funcs(&mut self, x: f64, b: &mut [f64]) {
        self.diff_table(x, self.ordm1);
        b[0] = 1.0;
        for j in 1..=self.ordm1 {
            let mut saved = 0.0;
            for (r, b_r) in b[..j].iter_mut().enumerate() {
                let den = self.rdel[r] + self.ldel[j - 1 - r];
                if den != 0.0 {
                    let term = *b_r / den;
                    *b_r = saved + self.rdel[r] * term;
                    saved = self.ldel[j - 1 - r] * term;
                } else {
                    if r != 0 || self.rdel[r] != 0.0 {
                        *b_r = saved;
                    }
                    saved = 0.0;
                }
            }
            b[j] = saved;
        }
    }

    /// Slow evaluation of a derivative of one basis function. `self.a` must
    /// already carry either the relevant coefficient slice (spline_value) or
    /// a unit basis vector (spline_basis derivatives), exactly as GNU arranges
    /// before calling evaluate().
    fn evaluate(&mut self, x: f64, nder: i32) -> f64 {
        let mut outer = self.ordm1;
        if self.boundary && nder == self.ordm1 as i32 {
            return 0.0;
        }

        // Differentiate the polynomial coefficients `nder` times. Each pass
        // consumes one order and mirrors the pointer-walking triangular loop
        // in GNU's evaluate().
        let mut remaining = nder;
        while remaining > 0 {
            if outer == 0 {
                break;
            }
            for j in 0..outer {
                let left_index = self.curs - outer as isize + j as isize;
                let denominator = self.knots[(left_index + outer as isize) as usize]
                    - self.knots[left_index as usize];
                self.a[j] = outer as f64 * (self.a[j + 1] - self.a[j]) / denominator;
            }
            outer -= 1;
            remaining -= 1;
        }

        self.diff_table(x, outer);
        // de Boor's triangular combination. GNU's while(outer--) enters the
        // body with outer already decremented, hence this descending rewrite.
        while outer > 0 {
            let level = outer - 1;
            for j in 0..=level {
                let lindex = level - j;
                let rindex = j;
                self.a[j] = (self.a[j + 1] * self.ldel[lindex] + self.a[j] * self.rdel[rindex])
                    / (self.rdel[rindex] + self.ldel[lindex]);
            }
            outer = level;
        }
        self.a[0]
    }
}

fn real_vector_argument(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<f64>, RSignal> {
    let coerced = coerce_real(heap, interner, value)?;
    match heap.object(coerced) {
        Some(RObject::Real(values)) => Ok(values.clone()),
        _ => Err(EvalError::TypeError("numeric argument expected").into()),
    }
}

fn integer_vector_argument(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<Vec<i32>, RSignal> {
    let coerced = coerce_integer(heap, interner, value, caller_env)?;
    match heap.object(coerced) {
        Some(RObject::Integer(values)) => Ok(values.clone()),
        _ => Err(EvalError::TypeError("integer argument expected").into()),
    }
}

fn order_argument(heap: &Heap, value: ValueId) -> i32 {
    first_as_integer(heap, value)
}

/// `.Call(C_spline_value, knots, coeff, ord, x, deriv)` — evaluate the spline
/// sum at x. Inputs outside the representable knot span are R_NaN exactly as
/// GNU's spline_value arranges.
pub(super) fn spline_value_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(EvalError::TypeError("spline_value expects 5 arguments").into());
    }
    let knots = real_vector_argument(heap, interner, values[0])?;
    let coeff = real_vector_argument(heap, interner, values[1])?;
    let ord = order_argument(heap, values[2]);
    let x = real_vector_argument(heap, interner, values[3])?;
    let deriv = order_argument(heap, values[4]);
    if ord == r_core::object::NA_INTEGER || ord <= 0 {
        return Err(EvalError::Condition("'ord' must be a positive integer".to_string()).into());
    }
    let ord = ord as usize;
    let nk = knots.len();
    let mut state = SplineState::new(&knots, ord);
    let mut out = Vec::with_capacity(x.len());
    for &xx in &x {
        state.set_cursor(xx);
        if state.curs < ord as isize || state.curs > nk as isize - ord as isize {
            out.push(f64::NAN);
            continue;
        }
        let start = state.curs as usize - ord;
        state.a.fill(0.0);
        if start < coeff.len() {
            let end = (start + ord).min(coeff.len());
            state.a[..end - start].copy_from_slice(&coeff[start..end]);
        }
        out.push(state.evaluate(xx, deriv));
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `.Call(C_spline_basis, knots, ord, x, derivs)` — evaluate each row's
/// possibly nonzero B-spline basis functions. The result is an ord-by-nx
/// column-major matrix with GNU's capitalized `Offsets` integer attribute.
pub(super) fn spline_basis_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(EvalError::TypeError("spline_basis expects 4 arguments").into());
    }
    let knots = real_vector_argument(heap, interner, values[0])?;
    let ord = order_argument(heap, values[1]);
    let x = real_vector_argument(heap, interner, values[2])?;
    // .Call adapters evaluate outside a walking R frame — the warning
    // lattice attributes to the global context exactly as GNU's native
    // coercion arranges.
    let caller_env = heap.packages.global_env_id.unwrap_or(ValueId::EMPTY_ENV);
    let derivs = integer_vector_argument(heap, interner, values[3], caller_env)?;
    if ord == r_core::object::NA_INTEGER || ord <= 0 {
        return Err(EvalError::Condition("'ord' must be a positive integer".to_string()).into());
    }
    if derivs.is_empty() {
        return Err(EvalError::Condition("empty 'derivs'".to_string()).into());
    }
    let ord = ord as usize;
    let nk = knots.len();
    let nx = x.len();
    let mut state = SplineState::new(&knots, ord);
    let mut data = vec![0.0; ord * nx];
    let mut offsets = Vec::with_capacity(nx);

    for (i, &xx) in x.iter().enumerate() {
        state.set_cursor(xx);
        let io = state.curs - ord as isize;
        offsets.push(io as i32);
        let der_i = derivs[i % derivs.len()];
        if io < 0 || io > nk as isize {
            for j in 0..ord {
                data[i * ord + j] = f64::NAN;
            }
        } else if der_i > 0 {
            if der_i >= ord as i32 {
                let message = if derivs.len() == 1 {
                    format!("derivs = {der_i} >= ord = {ord}, but should be in {{0,..,ord-1}}")
                } else {
                    format!(
                        "derivs[{}] = {der_i} >= ord = {ord}, but should be in {{0,..,ord-1}}",
                        i + 1
                    )
                };
                return Err(EvalError::Condition(message).into());
            }
            for basis_index in 0..ord {
                state.a.fill(0.0);
                state.a[basis_index] = 1.0;
                data[i * ord + basis_index] = state.evaluate(xx, der_i);
            }
        } else {
            let mut row = vec![0.0; ord];
            state.basis_funcs(xx, &mut row);
            data[i * ord..(i + 1) * ord].copy_from_slice(&row);
        }
    }

    let result = heap.alloc(RObject::Real(data));
    let dim = heap.alloc(RObject::Integer(vec![ord as i32, nx as i32]));
    let result = copy_with_attrib(heap, interner, result, "dim", dim).map_err(RSignal::from)?;
    let offsets = heap.alloc(RObject::Integer(offsets));
    copy_with_attrib(heap, interner, result, "Offsets", offsets).map_err(RSignal::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnu_unit_knot_recurrence_fixture() {
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let mut state = SplineState::new(&knots, 4);
        let mut row = [0.0; 4];
        state.set_cursor(0.5);
        state.basis_funcs(0.5, &mut row);
        assert_eq!(row, [0.125, 0.375, 0.375, 0.125]);
    }
}
