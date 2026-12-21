use super::*;

/// GNU's La_rcond_type exactly — the one-character norm string uppercased,
/// '1' aliasing to 'O', every other input the argument error GNU's LAPACK
/// bridge raises.
fn la_rcond_type(text: &str) -> Result<char, RSignal> {
    if text.chars().count() != 1 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be a character string of string length 1"
        ))));
    }
    let up = text.chars().next().unwrap_or('O').to_ascii_uppercase();
    match up {
        '1' | 'O' => Ok('O'),
        'I' => Ok('I'),
        _ => Err(RSignal::error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be one of '1','O', or 'I'"
        )))),
    }
}

/// GNU's La_valid_uplo exactly — the one-character uplo string uppercased.
fn la_valid_uplo(text: &str) -> Result<char, RSignal> {
    if text.chars().count() != 1 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be a character string of string length 1"
        ))));
    }
    let up = text.chars().next().unwrap_or('U').to_ascii_uppercase();
    match up {
        'U' | 'L' => Ok(up),
        _ => Err(RSignal::error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be 'U' or 'L'"
        )))),
    }
}

/// The dim attribute as a matrix shape exactly as GNU's isMatrix arranges —
/// two dimensions or no matrix at all.
fn la_matrix_dims(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<(usize, usize)> {
    match get_attrib(heap, interner, value, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) if v.len() == 2 => Some((v[0] as usize, v[1] as usize)),
            Some(RObject::Real(v)) if v.len() == 2 => Some((v[0] as usize, v[1] as usize)),
            _ => None,
        },
        None => None,
    }
}

/// Evaluate the raw internal-call arguments exactly as the .Internal
/// bridge arranges — positional, promises forced.
fn la_eval_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
    count: usize,
) -> Result<Vec<ValueId>, RSignal> {
    let raw = raw_args(heap, inner_args);
    let mut ops: Vec<ValueId> = Vec::new();
    for expr in raw.iter().take(count) {
        let v = eval(heap, interner, *expr, caller_env)?;
        ops.push(force_if_promise(heap, interner, v)?);
    }
    Ok(ops)
}

/// GNU's La_dgecon exactly as modules/lapack/Lapack.c arranges — the real
/// general reciprocal condition estimate: dlange's anorm over the input,
/// dgetrf's factorization erroring exactly as the empty matrix does, zero
/// for the exactly singular, dgecon's dlacn2 walk otherwise. Non-square
/// inputs reach the same call sequence GNU's bridge arranges — rectangular
/// factorization with the square tail read of the storage, the trailing
/// beyond-storage rows padding zero exactly where GNU's read is undefined.
pub(super) fn la_dgecon_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = la_eval_operands(heap, interner, inner_args, caller_env, 2)?;
    if ops.len() < 2 {
        return Err(EvalError::TypeError("La_dgecon arity").into());
    }
    let dims = match la_matrix_dims(heap, interner, ops[0]) {
        Some(d) => d,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let norm = la_rcond_type(&norm_text)?;
    let (m, n) = dims;
    let vals = match reals_of_value(heap, ops[0]) {
        Ok(v) => v,
        Err(_) => {
            return Err(RSignal::error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let lda = m;
    let anorm = crate::lapack::dlange(norm, m, n, &vals, lda.max(1));
    let mut lu = vals;
    // The rectangular storage GNU passes — dgecon then reads n columns of
    // n rows from it exactly as the bridge arranges.
    let (info, _pivots) =
        crate::lapack::dgetrf(m, n, &mut lu, lda, || heap.check_numerical_limits())?;
    if info < 0 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "error code {info} from Lapack routine 'dgetrf()'"
        ))));
    }
    if info > 0 {
        return Ok(heap.alloc(RObject::Real(vec![0.0])));
    }
    // The n x n square read exactly as GNU's dgecon invocation — storage
    // beyond the factorization padding zero where GNU's read is undefined.
    let mut square = vec![0.0f64; n * n];
    for col in 0..n {
        for row in 0..n {
            if row < m {
                square[col * n + row] = lu.get(col * lda + row).copied().unwrap_or(0.0);
            }
        }
    }
    let (rcond, ginfo) = crate::lapack::dgecon(norm == 'O', n, &square, n.max(1), anorm);
    if ginfo < 0 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "error code {ginfo} from Lapack routine 'dgecon()'"
        ))));
    }
    Ok(heap.alloc(RObject::Real(vec![rcond])))
}

/// GNU's La_zgecon exactly — the complex general estimate, square-only as
/// the bridge validates.
pub(super) fn la_zgecon_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = la_eval_operands(heap, interner, inner_args, caller_env, 2)?;
    if ops.len() < 2 {
        return Err(EvalError::TypeError("La_zgecon arity").into());
    }
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let is_complex = matches!(heap.object(ops[0]), Some(RObject::Complex(_)));
    let dims = la_matrix_dims(heap, interner, ops[0]);
    if !is_complex || dims.is_none() {
        return Err(RSignal::error(EvalError::Condition(
            "'A' must be a complex matrix".to_string(),
        )));
    }
    let (m, n) = dims.unwrap_or((0, 0));
    if m != n {
        return Err(RSignal::error(EvalError::Condition(
            "'A' must be a *square* matrix".to_string(),
        )));
    }
    let norm = la_rcond_type(&norm_text)?;
    let vals: Vec<crate::lapack::C64> = match heap.object(ops[0]) {
        Some(RObject::Complex(entries)) => entries
            .iter()
            .map(|z| crate::lapack::C64 { r: z.r, i: z.i })
            .collect(),
        _ => Vec::new(),
    };
    let lda = n;
    let anorm = crate::lapack::zlange(norm, n, n, &vals, lda.max(1));
    let mut lu = vals;
    let (info, _pivots) =
        crate::lapack::zgetrf(n, n, &mut lu, lda, || heap.check_numerical_limits())?;
    if info < 0 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "error code {info} from Lapack routine 'zgetrf()'"
        ))));
    }
    if info > 0 {
        return Ok(heap.alloc(RObject::Real(vec![0.0])));
    }
    let (rcond, ginfo) = crate::lapack::zgecon(norm == 'O', n, &lu, lda.max(1), anorm);
    if ginfo < 0 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "error code {ginfo} from Lapack routine 'zgecon()'"
        ))));
    }
    Ok(heap.alloc(RObject::Real(vec![rcond])))
}

/// GNU's La_dtrcon/La_dtrcon3 exactly — the real triangular estimate, the
/// uplo hardcoded upper in the two-argument form exactly as the bridge
/// arranges.
pub(super) fn la_dtrcon_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
    with_uplo: bool,
) -> EvalResult {
    let ops = la_eval_operands(
        heap,
        interner,
        inner_args,
        caller_env,
        if with_uplo { 3 } else { 2 },
    )?;
    if ops.len() < 2 {
        return Err(EvalError::TypeError("La_dtrcon arity").into());
    }
    let dims = match la_matrix_dims(heap, interner, ops[0]) {
        Some(d) => d,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let (m, n) = dims;
    if m != n {
        return Err(RSignal::error(EvalError::Condition(
            "'A' must be a *square* matrix".to_string(),
        )));
    }
    let uplo = if with_uplo {
        let uplo_text = match ops.get(2).and_then(|v| string_operand(heap, interner, *v)) {
            Some(t) => t,
            None => {
                return Err(RSignal::error(EvalError::Condition(
                    "'uplo' must be a character string".to_string(),
                )));
            }
        };
        la_valid_uplo(&uplo_text)?
    } else {
        'U'
    };
    let norm = la_rcond_type(&norm_text)?;
    let vals = match reals_of_value(heap, ops[0]) {
        Ok(v) => v,
        Err(_) => {
            return Err(RSignal::error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let rcond = crate::lapack::dtrcon(
        norm == 'O',
        if uplo == 'U' {
            crate::lapack::Uplo::Upper
        } else {
            crate::lapack::Uplo::Lower
        },
        crate::lapack::Diag::NonUnit,
        n,
        &vals,
        n.max(1),
    );
    Ok(heap.alloc(RObject::Real(vec![rcond])))
}

/// GNU's La_ztrcon/La_ztrcon3 exactly — the complex triangular estimate.
pub(super) fn la_ztrcon_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    inner_args: ValueId,
    caller_env: ValueId,
    with_uplo: bool,
) -> EvalResult {
    let ops = la_eval_operands(
        heap,
        interner,
        inner_args,
        caller_env,
        if with_uplo { 3 } else { 2 },
    )?;
    if ops.len() < 2 {
        return Err(EvalError::TypeError("La_ztrcon arity").into());
    }
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let is_complex = matches!(heap.object(ops[0]), Some(RObject::Complex(_)));
    let dims = la_matrix_dims(heap, interner, ops[0]);
    if !is_complex || dims.is_none() {
        return Err(RSignal::error(EvalError::Condition(
            "'A' must be a complex matrix".to_string(),
        )));
    }
    let (m, n) = dims.unwrap_or((0, 0));
    if m != n {
        return Err(RSignal::error(EvalError::Condition(
            "'A' must be a *square* matrix".to_string(),
        )));
    }
    let uplo = if with_uplo {
        let uplo_text = match ops.get(2).and_then(|v| string_operand(heap, interner, *v)) {
            Some(t) => t,
            None => {
                return Err(RSignal::error(EvalError::Condition(
                    "'uplo' must be a character string".to_string(),
                )));
            }
        };
        la_valid_uplo(&uplo_text)?
    } else {
        'U'
    };
    let norm = la_rcond_type(&norm_text)?;
    let vals: Vec<crate::lapack::C64> = match heap.object(ops[0]) {
        Some(RObject::Complex(entries)) => entries
            .iter()
            .map(|z| crate::lapack::C64 { r: z.r, i: z.i })
            .collect(),
        _ => Vec::new(),
    };
    let rcond = crate::lapack::ztrcon(
        norm == 'O',
        if uplo == 'U' {
            crate::lapack::Uplo::Upper
        } else {
            crate::lapack::Uplo::Lower
        },
        crate::lapack::Diag::NonUnit,
        n,
        &vals,
        n.max(1),
    );
    Ok(heap.alloc(RObject::Real(vec![rcond])))
}

// src/modules/lapack/Lapack.c: La_solve and La_solve_cmplx. Validate
// both shapes before allocating an inverse or factoring a singular system.
struct SolveShape {
    n: usize,
    p: usize,
    matrix: bool,
    complex: bool,
}

impl SolveShape {
    fn new(
        heap: &Heap,
        interner: &SymbolInterner,
        a: ValueId,
        b: Option<ValueId>,
    ) -> Result<Self, EvalError> {
        let complex = matches!(heap.object(a), Some(RObject::Complex(_)))
            || b.is_some_and(|id| matches!(heap.object(id), Some(RObject::Complex(_))));
        if !complex
            && !matches!(
                r_core::prim::type_name(heap, a),
                "double" | "integer" | "logical"
            )
        {
            return Err(EvalError::TypeError("'a' must be a numeric matrix"));
        }
        let len = vector_length(heap, a).unwrap_or(0);
        let (n, m) = la_matrix_dims(heap, interner, a).unwrap_or((len, 1));
        if n == 0 {
            return Err(EvalError::TypeError("'a' is 0-diml"));
        }
        if n != m {
            return Err(EvalError::Condition(format!(
                "'a' ({n} x {m}) must be square"
            )));
        }
        if n.checked_mul(n) != Some(len) || n > i32::MAX as usize {
            return Err(EvalError::TypeError("invalid dimensions for 'a'"));
        }
        let (p, matrix) = if let Some(b) = b {
            let dims = la_matrix_dims(heap, interner, b);
            let blen = vector_length(heap, b).unwrap_or(0);
            let (rows, cols) = dims.unwrap_or((blen, 1));
            if cols == 0 {
                return Err(EvalError::TypeError("no right-hand side in 'b'"));
            }
            if rows != n {
                return Err(EvalError::Condition(format!(
                    "'b' ({rows} x {cols}) must be compatible with 'a' ({n} x {n})"
                )));
            }
            if rows.checked_mul(cols) != Some(blen) || cols > i32::MAX as usize {
                return Err(EvalError::TypeError("invalid dimensions for 'b'"));
            }
            (cols, dims.is_some())
        } else {
            (n, true)
        };
        Ok(Self {
            n,
            p,
            matrix,
            complex,
        })
    }

    fn admit(&self, heap: &Heap) -> Result<(), EvalError> {
        let Self { n, p, complex, .. } = *self;
        // LU + pivots, the in-place RHS, and the condition estimator's
        // two vectors, column sums and (real only) sign vector. Complex
        // copy-out converts C64 to RComplex after the factors are dropped.
        let width = if complex {
            size_of::<crate::lapack::C64>()
        } else {
            size_of::<f64>()
        };
        let workspace = size_of::<usize>()
            + 2 * width
            + 2 * size_of::<f64>()
            + if complex { 0 } else { size_of::<i32>() };
        let lu = n.saturating_mul(n).saturating_mul(width);
        let rhs = n.saturating_mul(p).saturating_mul(width);
        let extra = lu.saturating_add(n.saturating_mul(workspace));
        heap.check_allocation(
            rhs.saturating_add(if complex { extra.max(rhs) } else { extra }),
            1,
        )?;
        heap.check_numerical_limits()
    }

    fn attach(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        result: ValueId,
        a: ValueId,
        b: Option<ValueId>,
    ) {
        let labels = |id, index: usize| {
            let dimnames = get_attrib(heap, interner, id, "dimnames")?;
            let RObject::List(names) = heap.object(dimnames)? else {
                return None;
            };
            names
                .get(index)
                .copied()
                .filter(|&value| value != ValueId::NIL)
        };
        let rows = labels(a, 1);
        let cols = match b {
            Some(id) => labels(id, 1),
            None if get_attrib(heap, interner, a, "dim").is_none() => {
                get_attrib(heap, interner, a, "names")
            }
            None => labels(a, 0),
        };
        // This is a fresh answer. Install attributes without duplicating
        // the entire solution for each dim/dimnames assignment.
        if self.matrix {
            let dim = heap.alloc(RObject::Integer(vec![self.n as i32, self.p as i32]));
            arithmetic::install_attribute_in_place(heap, interner, result, "dim", dim);
            // GNU's complex bridge requires both dimnames components.
            let keep_labels = if self.complex {
                rows.is_some() && cols.is_some()
            } else {
                rows.is_some() || cols.is_some()
            };
            if keep_labels {
                let names = heap.alloc(RObject::List(vec![
                    rows.unwrap_or(ValueId::NIL),
                    cols.unwrap_or(ValueId::NIL),
                ]));
                arithmetic::install_attribute_in_place(heap, interner, result, "dimnames", names);
            }
        } else if let Some(names) = rows {
            arithmetic::install_attribute_in_place(heap, interner, result, "names", names);
        }
    }
}

fn check_solve_info(info: i32, routine: &str) -> Result<(), EvalError> {
    if info > 0 {
        return Err(EvalError::Condition(format!(
            "Lapack routine {routine}: system is exactly singular: U[{info},{info}] = 0"
        )));
    }
    if info < 0 {
        return Err(EvalError::Condition(format!(
            "argument {} of Lapack routine {routine} had invalid value",
            -info
        )));
    }
    Ok(())
}

fn check_solve_condition(rcond: f64, tol: f64) -> Result<(), EvalError> {
    if rcond < tol {
        let text = r_core::graphics::axis_scales::c_format_g(rcond);
        return Err(EvalError::Condition(format!(
            "system is computationally singular: reciprocal condition number = {text}"
        )));
    }
    Ok(())
}

fn solve_identity<T: Copy>(n: usize, zero: T, one: T) -> Vec<T> {
    let mut values = vec![zero; n * n];
    for i in 0..n {
        values[i * n + i] = one;
    }
    values
}

fn solve_columns<T>(
    heap: &Heap,
    pivots: &[usize],
    rhs: &mut [T],
    mut triangular: impl FnMut(crate::lapack::Uplo, crate::lapack::Diag, &mut [T]),
) -> Result<(), EvalError> {
    use crate::lapack::{Diag, Uplo};
    for column in rhs.chunks_exact_mut(pivots.len()) {
        heap.check_numerical_limits()?;
        for (j, &pivot) in pivots.iter().enumerate() {
            column.swap(j, pivot);
        }
        triangular(Uplo::Lower, Diag::Unit, column);
        triangular(Uplo::Upper, Diag::NonUnit, column);
    }
    Ok(())
}

fn solve_real(
    heap: &Heap,
    a: ValueId,
    b: Option<ValueId>,
    n: usize,
    tol: f64,
) -> Result<RObject, EvalError> {
    use crate::lapack::{Trans, dgecon, dgetrf, dlange, dtrsv};
    let mut lu = reals_of_value(heap, a)?;
    let mut rhs = if let Some(b) = b {
        reals_of_value(heap, b)?
    } else {
        solve_identity(n, 0., 1.)
    };
    let (info, pivots) = dgetrf(n, n, &mut lu, n, || heap.check_numerical_limits())?;
    check_solve_info(info, "dgesv")?;
    solve_columns(heap, &pivots, &mut rhs, |uplo, diag, column| {
        dtrsv(uplo, Trans::None, diag, n, &lu, n, column)
    })?;
    // LAPACK 3.11 and later must not run xGECON on non-finite factors.
    // GNU factors a coerced A in place, but copies an already-double A.
    if tol > 0. && lu.iter().all(|x| x.is_finite()) {
        heap.check_numerical_limits()?;
        let original = match heap.object(a) {
            Some(RObject::Real(x)) => x,
            _ => &lu,
        };
        let norm = dlange('O', n, n, original, n);
        check_solve_condition(dgecon(true, n, &lu, n, norm).0, tol)?;
    }
    Ok(RObject::Real(rhs))
}

fn solve_complex(
    heap: &Heap,
    a: ValueId,
    b: Option<ValueId>,
    n: usize,
    tol: f64,
) -> Result<RObject, EvalError> {
    use crate::lapack::{C64, Trans, zgecon, zgetrf, zlange, ztrsv};
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};
    let values = |id| -> Result<Vec<C64>, EvalError> {
        Ok(match heap.object(id) {
            Some(RObject::Complex(v)) => v.iter().map(|z| C64 { r: z.r, i: z.i }).collect(),
            Some(RObject::Real(v)) => v.iter().map(|&r| C64 { r, i: 0. }).collect(),
            Some(RObject::Integer(v) | RObject::Logical(v)) => v
                .iter()
                .map(|&x| C64 {
                    r: if x == NA_INTEGER {
                        f64::from_bits(NA_REAL_BITS)
                    } else {
                        f64::from(x)
                    },
                    i: 0.,
                })
                .collect(),
            _ => return Err(EvalError::TypeError("numeric argument expected")),
        })
    };
    let mut lu = values(a)?;
    let mut rhs = if let Some(b) = b {
        values(b)?
    } else {
        solve_identity(n, C64::ZERO, C64::ONE)
    };
    let original_norm = (tol > 0. && matches!(heap.object(a), Some(RObject::Complex(_))))
        .then(|| zlange('O', n, n, &lu, n));
    let (info, pivots) = zgetrf(n, n, &mut lu, n, || heap.check_numerical_limits())?;
    check_solve_info(info, "zgesv")?;
    solve_columns(heap, &pivots, &mut rhs, |uplo, diag, column| {
        ztrsv(uplo, Trans::None, diag, n, &lu, n, column)
    })?;
    if tol > 0. && lu.iter().all(|z| z.r.is_finite() && z.i.is_finite()) {
        heap.check_numerical_limits()?;
        let norm = original_norm.unwrap_or_else(|| zlange('O', n, n, &lu, n));
        check_solve_condition(zgecon(true, n, &lu, n, norm).0, tol)?;
    }
    drop(lu);
    drop(pivots);
    Ok(RObject::Complex(
        rhs.into_iter()
            .map(|z| RComplex { r: z.r, i: z.i })
            .collect(),
    ))
}

pub fn solve_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut slots = r_core::prim::match_raw_args_with_warnings(
        heap,
        interner,
        args,
        caller_env,
        &["a", "b", "tol", "LINPACK", "..."],
    )?;
    if slots[3].is_some_and(|v| v != ValueId::MISSING) {
        return Err(
            EvalError::TypeError("the LINPACK argument has been defunct since R 3.1.0").into(),
        );
    }
    for slot in slots.iter_mut().take(3) {
        if let Some(expr) = slot.filter(|&id| id != ValueId::MISSING) {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = roots.protect(force_if_promise(heap, interner, value)?);
            *slot = Some(value);
        } else {
            *slot = None;
        }
    }
    let a = slots[0].ok_or(EvalError::TypeError(
        "argument \"a\" is missing, with no default",
    ))?;
    let b = slots[1];
    let tol = slots[2].map_or(f64::EPSILON, |id| {
        r_core::prim::first_real(heap, id).unwrap_or(f64::NAN)
    });
    // Reject incompatible compact sequences using their length metadata.
    // Materialization may consume the remaining budget even for valid shapes.
    let shape = SolveShape::new(heap, interner, a, b)?;
    shape.admit(heap)?;
    let coerce = |heap: &mut Heap, interner: &mut SymbolInterner, id| -> EvalResult {
        let id = r_core::prim::materialize_operand(heap, id)?;
        if matches!(
            heap.object(id),
            Some(
                RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_) | RObject::Complex(_)
            )
        ) {
            Ok(id)
        } else if shape.complex {
            coercion::coerce_complex(heap, interner, id, caller_env)
        } else {
            coercion::coerce_double(heap, interner, id, Some(caller_env))
        }
    };
    let lhs = roots.protect(coerce(heap, interner, a)?);
    let rhs = b
        .map(|id| coerce(heap, interner, id).map(|value| roots.protect(value)))
        .transpose()?;
    // Coercion can itself invoke warning handlers.
    if vector_length(heap, lhs) != Some(shape.n * shape.n)
        || rhs.is_some_and(|id| vector_length(heap, id) != Some(shape.n * shape.p))
    {
        return Err(EvalError::TypeError("invalid dimensions after coercion").into());
    }
    shape.admit(heap)?;
    let answer = if shape.complex {
        solve_complex(heap, lhs, rhs, shape.n, tol)?
    } else {
        solve_real(heap, lhs, rhs, shape.n, tol)?
    };
    let result = roots.protect(heap.alloc(answer));
    shape.attach(heap, interner, result, a, b);
    Ok(result)
}

pub(super) fn backsolve_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Triangular system solving exactly as GNU — columnwise over
    // matrix right-hand sides, substitution direction following
    // upper.tri and transpose (with GNU partial argument matching
    // so e.g. `upper = FALSE` binds `upper.tri`).
    let matched = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["r", "x", "k", "upper.tri", "transpose"],
    )?;
    let r_arg = matched[0].ok_or(EvalError::TypeError("backsolve requires r and x"))?;
    let x_arg = matched[1].ok_or(EvalError::TypeError("backsolve requires r and x"))?;
    let r_dims: Vec<usize> = match get_attrib(heap, interner, r_arg, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if r_dims.len() != 2 || r_dims[0] != r_dims[1] {
        return Err(EvalError::TypeError("backsolve requires a square matrix").into());
    }
    let n = r_dims[0];
    let r_vals = reals_of_value(heap, r_arg).map_err(RSignal::from)?;
    let rat = |i: usize, j: usize| r_vals.get(j * n + i).copied().unwrap_or(0.0);
    let k = matched[2]
        .and_then(|v| first_real(heap, v).ok())
        .map(|v| v as usize)
        .unwrap_or(n);
    let upper_tri = matched[3].map(|v| logical_scalar(heap, v)).unwrap_or(true);
    let transpose = matched[4].map(|v| logical_scalar(heap, v)).unwrap_or(false);
    let eff = k.min(n);
    let b_is_matrix = get_attrib(heap, interner, x_arg, "dim").is_some();
    let b_dims: Vec<usize> = match get_attrib(heap, interner, x_arg, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let b_vals = reals_of_value(heap, x_arg).map_err(RSignal::from)?;
    let ncols = if b_is_matrix {
        *b_dims.get(1).unwrap_or(&1)
    } else {
        1
    };
    // GNU's C_dtrsm consumes rhs with its own row stride. When k < nrow(rhs)
    // the trailing rows are inert, but they still separate matrix columns;
    // using the triangular order n here shifts later columns left exactly as
    // PR#14936 / r60116:7 exposed.
    let b_nrow = if b_is_matrix {
        *b_dims.first().unwrap_or(&n)
    } else {
        b_vals.len()
    };
    let mut out = vec![0.0f64; eff * ncols];
    for col in 0..ncols {
        let mut x = vec![0.0f64; eff];
        let b: Vec<f64> = (0..eff)
            .map(|i| b_vals.get(col * b_nrow + i).copied().unwrap_or(0.0))
            .collect();
        if transpose {
            // R' x = b — forward substitution when R upper,
            // backward when lower.
            if upper_tri {
                for i in 0..eff {
                    let mut acc = b[i];
                    #[allow(clippy::needless_range_loop)]
                    // index arithmetic is the algorithm
                    for j in 0..i {
                        acc -= rat(j, i) * x[j];
                    }
                    x[i] = acc / rat(i, i);
                }
            } else {
                for i in (0..eff).rev() {
                    let mut acc = b[i];
                    #[allow(clippy::needless_range_loop)]
                    // index arithmetic is the algorithm
                    for j in (i + 1)..eff {
                        acc -= rat(j, i) * x[j];
                    }
                    x[i] = acc / rat(i, i);
                }
            }
        } else if upper_tri {
            for i in (0..eff).rev() {
                let mut acc = b[i];
                #[allow(clippy::needless_range_loop)] // index arithmetic is the algorithm
                for j in (i + 1)..eff {
                    acc -= rat(i, j) * x[j];
                }
                x[i] = acc / rat(i, i);
            }
        } else {
            for i in 0..eff {
                let mut acc = b[i];
                #[allow(clippy::needless_range_loop)] // index arithmetic is the algorithm
                for j in 0..i {
                    acc -= rat(i, j) * x[j];
                }
                x[i] = acc / rat(i, i);
            }
        }
        for i in 0..eff {
            out[col * eff + i] = x[i];
        }
    }
    let result = heap.alloc(RObject::Real(out));
    if b_is_matrix {
        let out_dims: Vec<i32> = vec![eff as i32, ncols as i32];
        let dim_obj = heap.alloc(RObject::Integer(out_dims));
        return copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from);
    }
    Ok(result)
}
