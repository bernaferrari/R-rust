use super::*;

/// GNU's La_rcond_type exactly — the one-character norm string uppercased,
/// '1' aliasing to 'O', every other input the argument error GNU's LAPACK
/// bridge raises.
fn la_rcond_type(text: &str) -> Result<char, RSignal> {
    if text.chars().count() != 1 {
        return Err(RSignal::Error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be a character string of string length 1"
        ))));
    }
    let up = text.chars().next().unwrap_or('O').to_ascii_uppercase();
    match up {
        '1' | 'O' => Ok('O'),
        'I' => Ok('I'),
        _ => Err(RSignal::Error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be one of '1','O', or 'I'"
        )))),
    }
}

/// GNU's La_valid_uplo exactly — the one-character uplo string uppercased.
fn la_valid_uplo(text: &str) -> Result<char, RSignal> {
    if text.chars().count() != 1 {
        return Err(RSignal::Error(EvalError::Condition(format!(
            "argument type[1]='{text}' must be a character string of string length 1"
        ))));
    }
    let up = text.chars().next().unwrap_or('U').to_ascii_uppercase();
    match up {
        'U' | 'L' => Ok(up),
        _ => Err(RSignal::Error(EvalError::Condition(format!(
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
            return Err(RSignal::Error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::Error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let norm = la_rcond_type(&norm_text)?;
    let (m, n) = dims;
    let vals = match reals_of_value(heap, ops[0]) {
        Ok(v) => v,
        Err(_) => {
            return Err(RSignal::Error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let lda = m;
    let anorm = crate::lapack::dlange(norm, m, n, &vals, lda.max(1));
    let mut lu = vals;
    // The rectangular storage GNU passes — dgecon then reads n columns of
    // n rows from it exactly as the bridge arranges.
    let (info, _pivots) = crate::lapack::dgetrf(m, n, &mut lu, lda);
    if info < 0 {
        return Err(RSignal::Error(EvalError::Condition(format!(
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
        return Err(RSignal::Error(EvalError::Condition(format!(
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
            return Err(RSignal::Error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let is_complex = matches!(heap.object(ops[0]), Some(RObject::Complex(_)));
    let dims = la_matrix_dims(heap, interner, ops[0]);
    if !is_complex || dims.is_none() {
        return Err(RSignal::Error(EvalError::Condition(
            "'A' must be a complex matrix".to_string(),
        )));
    }
    let (m, n) = dims.unwrap_or((0, 0));
    if m != n {
        return Err(RSignal::Error(EvalError::Condition(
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
    let (info, _pivots) = crate::lapack::zgetrf(n, n, &mut lu, lda);
    if info < 0 {
        return Err(RSignal::Error(EvalError::Condition(format!(
            "error code {info} from Lapack routine 'zgetrf()'"
        ))));
    }
    if info > 0 {
        return Ok(heap.alloc(RObject::Real(vec![0.0])));
    }
    let (rcond, ginfo) = crate::lapack::zgecon(norm == 'O', n, &lu, lda.max(1), anorm);
    if ginfo < 0 {
        return Err(RSignal::Error(EvalError::Condition(format!(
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
            return Err(RSignal::Error(EvalError::Condition(
                "'A' must be a numeric matrix".to_string(),
            )));
        }
    };
    let norm_text = match string_operand(heap, interner, ops[1]) {
        Some(t) => t,
        None => {
            return Err(RSignal::Error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let (m, n) = dims;
    if m != n {
        return Err(RSignal::Error(EvalError::Condition(
            "'A' must be a *square* matrix".to_string(),
        )));
    }
    let uplo = if with_uplo {
        let uplo_text = match ops.get(2).and_then(|v| string_operand(heap, interner, *v)) {
            Some(t) => t,
            None => {
                return Err(RSignal::Error(EvalError::Condition(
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
            return Err(RSignal::Error(EvalError::Condition(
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
            return Err(RSignal::Error(EvalError::Condition(
                "'norm' must be a character string".to_string(),
            )));
        }
    };
    let is_complex = matches!(heap.object(ops[0]), Some(RObject::Complex(_)));
    let dims = la_matrix_dims(heap, interner, ops[0]);
    if !is_complex || dims.is_none() {
        return Err(RSignal::Error(EvalError::Condition(
            "'A' must be a complex matrix".to_string(),
        )));
    }
    let (m, n) = dims.unwrap_or((0, 0));
    if m != n {
        return Err(RSignal::Error(EvalError::Condition(
            "'A' must be a *square* matrix".to_string(),
        )));
    }
    let uplo = if with_uplo {
        let uplo_text = match ops.get(2).and_then(|v| string_operand(heap, interner, *v)) {
            Some(t) => t,
            None => {
                return Err(RSignal::Error(EvalError::Condition(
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

/// GNU's solve exactly as Lapack dgesv arranges: LU factorization with
/// partial pivoting in dgetf2's operation order, then dgetrs's forward
/// and backward triangular passes. solve(a) inverts through the identity
/// exactly as GNU; vector right-hand sides return vectors exactly as
/// GNU's shape discipline.
pub fn solve_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's formals exactly — a, b, tol binding by tag or position
    // exactly as the closure's matching arranges; the raw positional
    // scan misread a tagged tol as the right-hand side.
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["a", "b", "tol", "LINPACK"],
    )?;
    let mut positional: Vec<ValueId> = Vec::new();
    for slot in slots.iter().take(3) {
        match slot {
            Some(v) => positional.push(*v),
            None => break,
        }
    }
    if positional.is_empty() {
        return Err(EvalError::TypeError("solve requires a matrix").into());
    }
    let a_val = positional[0];
    let a_dims: Vec<usize> = match get_attrib(heap, interner, a_val, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if a_dims.len() != 2 || a_dims[0] != a_dims[1] {
        return Err(EvalError::Condition("solve requires a square matrix".to_string()).into());
    }
    let n = a_dims[0];
    let a_vals = reals_of_value(heap, a_val).map_err(RSignal::from)?;
    // Column-major working copy exactly as Lapack's storage.
    let mut lu: Vec<f64> = (0..n * n)
        .map(|idx| a_vals.get(idx).copied().unwrap_or(0.0))
        .collect();
    let mut pivots = vec![0usize; n];
    // dgetf2 exactly: column by column, pivot on the maximum magnitude
    // at or below the diagonal, scale below, rank-one update trailing.
    let mut singular = false;
    let mut singular_index = 0usize;
    for j in 0..n {
        let mut piv = j;
        let mut best = lu[j * n + j].abs();
        for i in (j + 1)..n {
            let mag = lu[j * n + i].abs();
            if mag > best {
                best = mag;
                piv = i;
            }
        }
        pivots[j] = piv;
        if lu[j * n + piv] == 0.0 && !singular {
            singular = true;
            singular_index = j;
        }
        if piv != j {
            for col in 0..n {
                lu.swap(col * n + j, col * n + piv);
            }
        }
        if lu[j * n + j] != 0.0 && j + 1 < n {
            let inv = 1.0 / lu[j * n + j];
            for i in (j + 1)..n {
                lu[j * n + i] *= inv;
            }
            for col in (j + 1)..n {
                for i in (j + 1)..n {
                    lu[col * n + i] -= lu[j * n + i] * lu[col * n + j];
                }
            }
        }
    }
    if singular {
        return Err(EvalError::Condition(format!(
            "Lapack routine dgesv: system is exactly singular: U[{},{}] = 0",
            singular_index + 1,
            singular_index + 1
        ))
        .into());
    }
    // GNU's La_solve conditioning exactly: with tol positive the LU
    // factorization feeds a reciprocal condition estimate — rcond below
    // tol is the computationally-singular error before any solve runs.
    let tol = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(2.220446049250313e-16);
    if tol > 0.0 {
        // dlange's 1-norm of the original exactly — the maximum column
        // sum of magnitudes.
        let anorm: f64 = (0..n)
            .map(|col| {
                (0..n)
                    .map(|row| a_vals.get(col * n + row).copied().unwrap_or(0.0).abs())
                    .sum::<f64>()
            })
            .fold(0.0, f64::max);
        // The 1-norm inverse estimate exactly as dgecon's dlacn2 —
        // Hager/Higham's reverse-communication iteration solving A and
        // A-transpose systems against the existing factorization. O(n)
        // workspace, O(n^2) per iteration: no inverse materializes.
        // lu_solve applies the pivots, unit-forward L, backward U
        // exactly as dgetrs; lu_solve_transpose runs U-transpose
        // forward, L-transpose backward, and the inverse pivot order.
        let lu_solve = |x: &mut [f64]| {
            for (j, &pivot) in pivots.iter().enumerate().take(n) {
                if pivot != j {
                    x.swap(j, pivot);
                }
            }
            for j in 0..n {
                if x[j] != 0.0 {
                    for i in (j + 1)..n {
                        x[i] -= lu[j * n + i] * x[j];
                    }
                }
            }
            for j in (0..n).rev() {
                x[j] /= lu[j * n + j];
                if j > 0 && x[j] != 0.0 {
                    for i in 0..j {
                        x[i] -= lu[j * n + i] * x[j];
                    }
                }
            }
        };
        let lu_solve_transpose = |x: &mut [f64]| {
            // U-transpose is lower triangular with the U diagonal.
            for i in 0..n {
                let mut acc = x[i];
                for j in 0..i {
                    acc -= lu[i * n + j] * x[j];
                }
                x[i] = acc / lu[i * n + i];
            }
            // L-transpose is unit upper triangular.
            for i in (0..n).rev() {
                let mut acc = x[i];
                for j in (i + 1)..n {
                    acc -= lu[i * n + j] * x[j];
                }
                x[i] = acc;
            }
            // The inverse permutation applies the interchanges in
            // reverse exactly as P-transpose arranges.
            for j in (0..n).rev() {
                if pivots[j] != j {
                    x.swap(j, pivots[j]);
                }
            }
        };
        let invnorm: f64 = {
            let scale = 1.0 / n as f64;
            let mut x = vec![scale; n];
            let mut est = 0.0f64;
            let mut last_j: Option<usize> = None;
            for _ in 0..5 {
                let mut y = x.clone();
                lu_solve(&mut y);
                let gamma: f64 = y.iter().map(|v| v.abs()).sum();
                let sign: Vec<f64> = y
                    .iter()
                    .map(|v| if *v < 0.0 { -1.0 } else { 1.0 })
                    .collect();
                let mut z = sign;
                lu_solve_transpose(&mut z);
                let (j, zmax) = z
                    .iter()
                    .enumerate()
                    .fold((0usize, 0.0f64), |(bi, bv), (i, v)| {
                        if v.abs() > bv { (i, v.abs()) } else { (bi, bv) }
                    });
                let ztx: f64 = z.iter().zip(x.iter()).map(|(a, b)| a * b).sum();
                // The argmax test exactly as Higham's convergence check —
                // no gain beyond the current combination ends the walk,
                // and a repeated argmax index stops the cycling.
                if zmax <= ztx || last_j == Some(j) {
                    est = gamma;
                    break;
                }
                est = gamma;
                last_j = Some(j);
                x = vec![0.0; n];
                x[j] = 1.0;
            }
            // The alternating-vector final bound exactly as dlacn2's
            // epilogue — the scaled harmonic sign pattern catches the
            // estimate the sign walk misses.
            let mut alt: Vec<f64> = (0..n)
                .map(|i| {
                    let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                    sign * (1.0 + i as f64 / (n.saturating_sub(1).max(1)) as f64)
                })
                .collect();
            lu_solve(&mut alt);
            let alt_norm: f64 = alt.iter().map(|v| v.abs()).sum();
            let alt_est = 2.0 * alt_norm / (3.0 * n as f64);
            est.max(alt_est)
        };
        let rcond = if anorm > 0.0 && invnorm > 0.0 {
            1.0 / (anorm * invnorm)
        } else {
            0.0
        };
        if rcond < tol {
            // GNU's %g exactly: six significant digits, scientific below
            // 1e-4, trailing zeros stripped.
            let abs = rcond.abs();
            let exp = if abs == 0.0 {
                0
            } else {
                abs.log10().floor() as i32
            };
            let text = if !(-4..6).contains(&exp) {
                let raw = format!("{:.5e}", rcond);
                match raw.split_once('e') {
                    Some((mant, ex)) => {
                        let mant = mant.trim_end_matches('0').trim_end_matches('.');
                        let ex_num: i32 = ex.parse().unwrap_or(0);
                        format!("{mant}e{ex_num:+03}")
                    }
                    None => raw,
                }
            } else {
                let decimals = (5 - exp).max(0) as usize;
                let raw = format!("{:.*}", decimals, rcond);
                raw.trim_end_matches('0').trim_end_matches('.').to_string()
            };
            return Err(EvalError::Condition(format!(
                "system is computationally singular: reciprocal condition number = {text}"
            ))
            .into());
        }
    }
    // The right-hand side: matrix or vector exactly as GNU, the inverse
    // form solving against the identity when b is missing.
    let (b_vals, ncols, b_was_matrix) = if let Some(b_val) = slots[1] {
        let b_is_matrix = get_attrib(heap, interner, b_val, "dim").is_some();
        let b_dims: Vec<usize> = match get_attrib(heap, interner, b_val, "dim") {
            Some(d) => match heap.object(d) {
                Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
                Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let vals = reals_of_value(heap, b_val).map_err(RSignal::from)?;
        let cols = if b_is_matrix {
            *b_dims.get(1).unwrap_or(&1)
        } else {
            1
        };
        (vals, cols, b_is_matrix)
    } else {
        let mut ident = vec![0.0f64; n * n];
        for i in 0..n {
            ident[i * n + i] = 1.0;
        }
        (ident, n, true)
    };
    // dgetrs exactly: apply the pivot interchanges, unit-forward then
    // backward triangular passes per column.
    let mut out = vec![0.0f64; n * ncols];
    for col in 0..ncols {
        let mut x: Vec<f64> = (0..n)
            .map(|i| b_vals.get(col * n + i).copied().unwrap_or(0.0))
            .collect();
        #[allow(clippy::needless_range_loop)] // index arithmetic is the algorithm
        for j in 0..n {
            if pivots[j] != j {
                x.swap(j, pivots[j]);
            }
        }
        for j in 0..n {
            if x[j] != 0.0 {
                for i in (j + 1)..n {
                    x[i] -= lu[j * n + i] * x[j];
                }
            }
        }
        for j in (0..n).rev() {
            x[j] /= lu[j * n + j];
            if j > 0 && x[j] != 0.0 {
                for i in 0..j {
                    x[i] -= lu[j * n + i] * x[j];
                }
            }
        }
        for i in 0..n {
            out[col * n + i] = x[i];
        }
    }
    let result = heap.alloc(RObject::Real(out));
    if b_was_matrix {
        let dim_vec = heap.alloc(RObject::Integer(vec![n as i32, ncols as i32]));
        let result =
            copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
        // GNU's dimnames lattice exactly — the inverse reads rows from
        // a's column names and columns from a's row names; the right-hand
        // side form keeps a's column names on rows and b's column names
        // on columns, absent pieces staying NULL exactly as GNU arranges.
        let a_dn = get_attrib(heap, interner, a_val, "dimnames");
        let row_names = a_dn.and_then(|dn| match heap.object(dn) {
            Some(RObject::List(items)) => items
                .get(1)
                .copied()
                .filter(|value| *value != ValueId::NIL),
            _ => None,
        });
        let col_names = if positional.len() > 1 || slots[1].is_some() {
            let b_val = slots[1].unwrap_or(ValueId::NIL);
            get_attrib(heap, interner, b_val, "dimnames").and_then(|dn| match heap.object(dn) {
                Some(RObject::List(items)) => items
                    .get(1)
                    .copied()
                    .filter(|value| *value != ValueId::NIL),
                _ => None,
            })
        } else {
            a_dn.and_then(|dn| match heap.object(dn) {
                Some(RObject::List(items)) => items
                    .first()
                    .copied()
                    .filter(|value| *value != ValueId::NIL),
                _ => None,
            })
        };
        if row_names.is_some() || col_names.is_some() {
            let nil_row = row_names.unwrap_or(ValueId::NIL);
            let nil_col = col_names.unwrap_or(ValueId::NIL);
            let dn_list = heap.alloc(RObject::List(vec![nil_row, nil_col]));
            return copy_with_attrib(heap, interner, result, "dimnames", dn_list)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Vector right-hand sides answer a vector named by a's column names,
    // again only when that component itself is non-NULL exactly as
    // La_solve's `if (!isNull(Adn))` / `VECTOR_ELT(Adn, 1)` lattice arranges.
    if let Some(colnames) = get_attrib(heap, interner, a_val, "dimnames").and_then(|dn| {
        match heap.object(dn) {
            Some(RObject::List(items)) => items
                .get(1)
                .copied()
                .filter(|value| *value != ValueId::NIL),
            _ => None,
        }
    }) {
        return copy_with_attrib(heap, interner, result, "names", colnames)
            .map_err(RSignal::from);
    }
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
    // upper.tri and transpose.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let r_dims: Vec<usize> = match get_attrib(heap, interner, operands[0], "dim") {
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
    let r_vals = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let rat = |i: usize, j: usize| r_vals.get(j * n + i).copied().unwrap_or(0.0);
    let mut upper_tri = true;
    let mut transpose = false;
    let mut k = n;
    // Positional and tagged arguments beyond (r, x) bind k,
    // upper.tri and transpose in call order exactly as GNU's
    // internal contract arranges — .Internal passes them
    // positionally, direct calls may tag them.
    let mut cursor = args;
    for position in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let slot = match tname.as_str() {
            "k" => Some(2usize),
            "upper.tri" => Some(3),
            "transpose" => Some(4),
            _ if tname.is_empty() && (2..=4).contains(&position) => Some(position),
            _ => None,
        };
        if let Some(s) = slot {
            let v = eval(heap, interner, car, caller_env)?;
            match s {
                2 => k = first_real(heap, v).unwrap_or(n as f64) as usize,
                3 => upper_tri = logical_scalar(heap, v),
                _ => transpose = logical_scalar(heap, v),
            }
        }
        cursor = next;
    }
    let eff = k.min(n);
    let b_is_matrix = get_attrib(heap, interner, operands[1], "dim").is_some();
    let b_dims: Vec<usize> = match get_attrib(heap, interner, operands[1], "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let b_vals = reals_of_value(heap, operands[1]).map_err(RSignal::from)?;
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
