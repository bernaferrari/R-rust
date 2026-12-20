//! GNU stats C_cor and C_cov share the same column-major calculation.
//! Rank transformation for Spearman is performed by the R wrapper.
use r_core::attrib::get_attrib;
use r_core::eval::EvalError;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_REAL_BITS, RObject};
use r_core::prim::{copy_with_attrib, reals_of_value, vector_length};

const NA: f64 = f64::from_bits(NA_REAL_BITS);

fn inherits_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    if !matches!(heap.object(value), Some(RObject::Integer(_))) {
        return false;
    }
    match get_attrib(heap, interner, value, "class").and_then(|id| heap.object(id)) {
        Some(RObject::String(classes)) => classes
            .iter()
            .any(|&class| interner.string_text(class) == "factor"),
        _ => false,
    }
}

const VAR_FACTOR_ERROR: &str = "Calling var(x) on a factor x is defunct.\n  Use something like 'all(duplicated(x)[-1L])' to test for a constant vector.";

struct Columns {
    values: Vec<f64>,
    rows: usize,
    count: usize,
    matrix: bool,
    names: ValueId,
}
impl Columns {
    fn read(heap: &Heap, interner: &SymbolInterner, id: ValueId) -> Result<Self, EvalError> {
        if let Some(len) = vector_length(heap, id) {
            heap.check_allocation(len, size_of::<f64>())?;
        }
        let values = reals_of_value(heap, id)?;
        let dim = get_attrib(heap, interner, id, "dim").and_then(|d| heap.object(d));
        let (rows, count, matrix) = match dim {
            Some(RObject::Integer(d)) if d.len() == 2 && d.iter().all(|&n| n >= 0) => {
                (d[0] as usize, d[1] as usize, true)
            }
            _ => (values.len(), 1, false),
        };
        if rows.checked_mul(count) != Some(values.len()) {
            return Err(EvalError::TypeError("incompatible dimensions"));
        }
        let names = match get_attrib(heap, interner, id, "dimnames").and_then(|d| heap.object(d)) {
            Some(RObject::List(d)) if d.len() == 2 => d[1],
            _ => ValueId::NIL,
        };
        Ok(Self {
            values,
            rows,
            count,
            matrix,
            names,
        })
    }
    fn column(&self, index: usize) -> &[f64] {
        &self.values[index * self.rows..(index + 1) * self.rows]
    }
}

pub fn native(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inputs: &[ValueId],
    correlation: bool,
) -> Result<(ValueId, bool), EvalError> {
    let &[x, y, policy, kendall] = inputs else {
        return Err(EvalError::TypeError("expected four covariance arguments"));
    };
    if x == ValueId::NIL {
        return Err(EvalError::TypeError("'x' is NULL"));
    }
    // GNU's native admission rejects factors before coercion even when an
    // is.numeric method admitted them through the public wrapper.
    if inherits_factor(heap, interner, x)
        || (y != ValueId::NIL && inherits_factor(heap, interner, y))
    {
        return Err(EvalError::TypeError(VAR_FACTOR_ERROR));
    }
    let policy = reals_of_value(heap, policy)?
        .first()
        .copied()
        .unwrap_or(0.0) as i32;
    if !(1..=5).contains(&policy) {
        return Err(EvalError::TypeError("invalid 'use' (computational method)"));
    }
    let kendall = reals_of_value(heap, kendall)?
        .first()
        .is_some_and(|&v| v == 1.0);
    let mut x = Columns::read(heap, interner, x)?;
    let other = (y != ValueId::NIL)
        .then(|| Columns::read(heap, interner, y))
        .transpose()?;
    let y = other.as_ref().unwrap_or(&x);
    if x.rows != y.rows {
        return Err(EvalError::TypeError("incompatible dimensions"));
    }
    if x.values.is_empty() && matches!(policy, 1 | 3) {
        return Err(EvalError::TypeError("'x' is empty"));
    }
    if policy == 2 && x.values.is_empty() {
        return Err(EvalError::TypeError("no complete element pairs"));
    }
    let len = x
        .count
        .checked_mul(y.count)
        .ok_or(EvalError::TypeError("correlation matrix is too large"))?;
    // A zero-column matrix may have a very large row count and no observations.
    let examined_rows = if len == 0 { 0 } else { x.rows };
    let scratch = examined_rows
        .checked_mul(size_of::<usize>() + size_of::<bool>())
        .and_then(|n| {
            len.checked_mul(size_of::<f64>())
                .and_then(|out| n.checked_add(out))
        })
        .ok_or(EvalError::TypeError("correlation matrix is too large"))?;
    heap.check_allocation(scratch, 1)?;
    let mut answer = Vec::new();
    answer
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("correlation matrix is too large"))?;
    let mut zero_sd = false;
    if policy == 4
        && !kendall
        && other.is_none()
        && x.rows > 1
        && len > 0
        && x.values.iter().all(|v| v.is_finite())
    {
        // The input is an owned copy. Center each column once and reuse
        // the lower triangle, keeping cov.c's unfiltered arithmetic order.
        let n = x.rows as f64;
        for col in x.values.chunks_exact_mut(x.rows) {
            let mut mean = col.iter().sum::<f64>() / n;
            if mean.is_finite() {
                mean += col.iter().map(|v| v - mean).sum::<f64>() / n;
            }
            for v in col {
                *v -= mean;
            }
        }
        answer.resize(len, 0.0);
        for j in 0..x.count {
            heap.check_numerical_limits()?;
            for i in j..x.count {
                let sum = x
                    .column(i)
                    .iter()
                    .zip(x.column(j))
                    .map(|(a, b)| a * b)
                    .sum::<f64>();
                let cov = sum / (n - 1.0);
                answer[i + j * x.count] = cov;
                answer[j + i * x.count] = cov;
            }
        }
        if correlation {
            for j in 0..x.count {
                let sd = answer[j + j * x.count].sqrt();
                for i in j + 1..x.count {
                    let other_sd = answer[i + i * x.count].sqrt();
                    let value = if sd == 0.0 || other_sd == 0.0 {
                        zero_sd = true;
                        NA
                    } else {
                        (answer[i + j * x.count] / (sd * other_sd)).clamp(-1.0, 1.0)
                    };
                    answer[i + j * x.count] = value;
                    answer[j + i * x.count] = value;
                }
                answer[j + j * x.count] = 1.0;
            }
        }
    } else {
        let y = other.as_ref().unwrap_or(&x);
        let complete: Vec<bool> = (0..examined_rows)
            .map(|r| {
                (0..x.count).all(|c| !x.column(c)[r].is_nan())
                    && (0..y.count).all(|c| !y.column(c)[r].is_nan())
            })
            .collect();
        if policy == 1 && complete.contains(&false) {
            return Err(EvalError::TypeError("missing observations in cov/cor"));
        }
        if len > 0 && (policy == 1 || policy == 2) && !complete.contains(&true) {
            return Err(EvalError::TypeError("no complete element pairs"));
        }
        let mut rows = Vec::with_capacity(examined_rows);
        for j in 0..y.count {
            for i in 0..x.count {
                let xx = x.column(i);
                let yy = y.column(j);
                rows.clear();
                rows.extend((0..x.rows).filter(|&r| match policy {
                    3 => !xx[r].is_nan() && !yy[r].is_nan(),
                    4 => true,
                    _ => complete[r],
                }));
                let value = if rows.len() < 2 {
                    NA
                } else if correlation && other.is_none() && policy != 3 && i == j {
                    1.0
                } else if policy == 4 && rows.iter().any(|&r| xx[r].is_nan() || yy[r].is_nan()) {
                    NA
                } else {
                    let (value, zero) = pair(xx, yy, &rows, kendall, policy, correlation);
                    zero_sd |= zero;
                    value
                };
                answer.push(value);
            }
        }
    }
    let y = other.as_ref().unwrap_or(&x);
    let mut result = heap.alloc(RObject::Real(answer));
    if x.matrix || y.matrix {
        let dim = heap.alloc(RObject::Integer(vec![x.count as i32, y.count as i32]));
        result = copy_with_attrib(heap, interner, result, "dim", dim)?;
        if x.names != ValueId::NIL || y.names != ValueId::NIL {
            let names = heap.alloc(RObject::List(vec![x.names, y.names]));
            result = copy_with_attrib(heap, interner, result, "dimnames", names)?;
        }
    }
    Ok((result, zero_sd))
}

fn pair(
    x: &[f64],
    y: &[f64],
    rows: &[usize],
    kendall: bool,
    policy: i32,
    correlation: bool,
) -> (f64, bool) {
    let pairwise = policy == 3;
    let (mut sum, mut vx, mut vy) = (0.0, 0.0, 0.0);
    if kendall {
        let sign = |a: f64, b: f64| {
            if a > b {
                1.0
            } else if a < b {
                -1.0
            } else {
                0.0
            }
        };
        for (k, &r) in rows.iter().enumerate() {
            for &s in &rows[..k] {
                let dx = sign(x[r], x[s]);
                let dy = sign(y[r], y[s]);
                sum += dx * dy;
                vx += dx * dx;
                vy += dy * dy;
            }
        }
    } else {
        let mean = |data: &[f64]| {
            let mut m = rows.iter().map(|&r| data[r]).sum::<f64>() / rows.len() as f64;
            // GNU complete/everything mean corrects finite first-pass means.
            if !pairwise && m.is_finite() {
                m += rows.iter().map(|&r| data[r] - m).sum::<f64>() / rows.len() as f64;
            }
            m
        };
        let mx = mean(x);
        let my = mean(y);
        for &r in rows {
            let dx = x[r] - mx;
            let dy = y[r] - my;
            // The pinned GNU build contracts the filtered loops in
            // cov.c, while the unfiltered "everything" loop rounds the
            // products separately. This affects StructTS initial scaling.
            if policy == 4 {
                sum += dx * dy;
                vx += dx * dx;
                vy += dy * dy;
            } else {
                sum = dx.mul_add(dy, sum);
                vx = dx.mul_add(dx, vx);
                vy = dy.mul_add(dy, vy);
            }
        }
        let n1 = (rows.len() - 1) as f64;
        sum /= n1;
        vx /= n1;
        vy /= n1;
    }
    if !correlation {
        // GNU covariance sums both ordered Kendall pairs; correlation's
        // normalization cancels that factor, so its shared loop is unordered.
        return (if kendall && !pairwise { 2.0 * sum } else { sum }, false);
    }
    if vx == 0.0 || vy == 0.0 {
        (NA, true)
    } else {
        ((sum / (vx.sqrt() * vy.sqrt())).clamp(-1.0, 1.0), false)
    }
}
