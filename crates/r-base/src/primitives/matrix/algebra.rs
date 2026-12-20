//! Matrix algebra primitives (`%*%`, `crossprod`, `tcrossprod`, `max.col`).

use super::super::*;
use super::shape::matrix_shape;
use r_stats::matrix_madd as blas_madd;

/// Evaluate every supplied matrix operand once before the matrixOps
/// dispatch/fallback split. GNU's primitive entry receives an evaluated
/// argument spine; group dispatch then wraps those very values in promises
/// so a side-effecting operand evaluates exactly once either way.
fn eval_matrix_operands(
    roots: &r_core::roots::RootFrame,
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, _)) = pairlist_parts(heap, cursor) else {
            break;
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", operands.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        operands.push(roots.protect(materialize_operand(heap, forced)?));
        cursor = cdr;
    }
    Ok(operands)
}

/// Matrix algebra over dim-attributed vectors exactly as GNU: `%*%` is
/// the inner product with column-major layout, crossprod and tcrossprod
/// the transpose products.
/// GNU's crossprod/tcrossprod dimnames exactly: the result margins read
/// the source column names for crossprod and row names for tcrossprod,
/// one-argument forms mirroring the same margin twice. Nothing attaches
/// while neither margin carries names.
pub fn crossprod_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    x: ValueId,
    y: Option<ValueId>,
    op: PrimitiveId,
) -> Result<ValueId, RSignal> {
    let margin = if op == CROSSPROD { 1usize } else { 0usize };
    let extract =
        |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> (Option<ValueId>, Option<String>) {
            let Some(dn) = get_attrib(heap, interner, v, "dimnames") else {
                return (None, None);
            };
            let parts_len = match heap.object(dn) {
                Some(RObject::List(parts)) => parts.len(),
                _ => return (None, None),
            };
            // Only 2-D matrices contribute their column/row dimnames; a 1-D array
            // in crossprod(a) becomes (n x 1) whose column margin (1) is absent,
            // while in tcrossprod(a) margin 0 is its sole dimension.
            if margin >= parts_len {
                return (None, None);
            }
            let el = match heap.object(dn) {
                Some(RObject::List(parts)) => {
                    let c = parts[margin];
                    if c != ValueId::NIL && !matches!(heap.object(c), Some(RObject::Nil)) {
                        Some(c)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let nm = get_attrib(heap, interner, dn, "names").and_then(|ns| match heap.object(ns) {
                Some(RObject::String(vals)) => vals
                    .get(margin)
                    .map(|s| interner.string_text(*s).to_string())
                    .filter(|s| !s.is_empty()),
                _ => None,
            });
            (el, nm)
        };
    let (m1, n1) = extract(heap, interner, x);
    let (m2, n2) = extract(heap, interner, y.unwrap_or(x));
    if m1.is_none() && m2.is_none() && n1.is_none() && n2.is_none() {
        return Ok(result);
    }
    let e1 = m1.unwrap_or(ValueId::NIL);
    let e2 = m2.unwrap_or(ValueId::NIL);
    let mut dn = heap.alloc(RObject::List(vec![e1, e2]));
    if n1.is_some() || n2.is_some() {
        let dn_names = heap.alloc(RObject::String(vec![
            interner.intern_string(n1.as_deref().unwrap_or("")),
            interner.intern_string(n2.as_deref().unwrap_or("")),
        ]));
        dn = copy_with_attrib(heap, interner, dn, "names", dn_names).map_err(RSignal::from)?;
    }
    copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)
}

/// GNU R_max_col checks an entire row before drawing, including entries
/// after the apparent winner. Only random ties use the relative tolerance.
fn max_col(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let method = first_as_integer(heap, operands[1]);
    let matrix = operands[0];
    let (len, nr, nc) = matrix_shape(heap, interner, matrix);
    if nr.checked_mul(nc) != Some(len) {
        return Err(EvalError::TypeError("invalid matrix dimensions").into());
    }
    let matrix = if matches!(heap.object(matrix), Some(RObject::Real(_))) {
        matrix
    } else {
        heap.check_allocation(len, size_of::<f64>())?;
        coercion::coerce_double(heap, interner, matrix, Some(caller_env))?
    };
    let at = |heap: &Heap, index: usize| {
        match heap.object(matrix) {
            Some(RObject::Real(values)) => values.get(index).copied(),
            _ => None,
        }
        .ok_or(EvalError::TypeError("invalid matrix dimensions"))
    };
    heap.check_allocation(nr, size_of::<i32>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(nr)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let mut used_rng = false;
    'rows: for row in 0..nr {
        if nc == 0 {
            out.push(r_core::object::NA_INTEGER);
            continue;
        }
        let mut scale = 0.0_f64;
        for col in 0..nc {
            let x = at(heap, col * nr + row)?;
            if x.is_nan() {
                out.push(r_core::object::NA_INTEGER);
                continue 'rows;
            }
            if method == 1 && x.is_finite() {
                scale = scale.max(x.abs());
            }
        }
        if !(1..=3).contains(&method) {
            return Err(EvalError::TypeError("invalid 'ties_meth' {should not happen}").into());
        }
        let tolerance = 1e-5 * scale;
        let mut best = at(heap, row)?;
        let mut winner = 1;
        let mut ties = 1;
        for col in 1..nc {
            let x = at(heap, col * nr + row)?;
            if x > best + tolerance || (method == 3 && x == best) {
                best = x;
                winner = (col + 1) as i32;
                ties = 1;
            } else if method == 1 && x >= best - tolerance {
                // Reservoir sampling changes the selected index, not the
                // reference value used to compare subsequent candidates.
                ties += 1;
                if !used_rng {
                    sampling::import_sample_rng_state(heap, interner, caller_env)?;
                    used_rng = true;
                }
                if f64::from(ties) * heap.rng.unif() < 1.0 {
                    winner = (col + 1) as i32;
                }
            }
        }
        out.push(winner);
    }
    if used_rng {
        r_core::rng::sync_random_seed(heap, interner);
    }
    Ok(heap.alloc(RObject::Integer(out)))
}

// Matrix shape promotion is handled by the caller. Keep both inputs
// borrowed so a transpose, integer widening or a real/complex product
// never requires another full matrix on the Wasm heap.
fn matrix_product(
    heap: &Heap,
    op: PrimitiveId,
    pair: [ValueId; 2],
    (rows, inner, columns): (usize, usize, usize),
) -> Result<RObject, EvalError> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};

    const K_BLOCK: usize = 1024;

    #[derive(Clone, Copy)]
    enum RealView<'a> {
        Real(&'a [f64]),
        Int(&'a [i32]),
    }
    impl<'a> RealView<'a> {
        #[inline]
        fn get(self, i: usize) -> f64 {
            match self {
                Self::Real(v) => v[i],
                Self::Int(v) => {
                    let x = v[i];
                    if x == NA_INTEGER {
                        f64::from_bits(NA_REAL_BITS)
                    } else {
                        x as f64
                    }
                }
            }
        }
    }

    #[derive(Clone, Copy)]
    enum ComplexView<'a> {
        Complex(&'a [RComplex]),
        Real(RealView<'a>),
    }
    impl<'a> ComplexView<'a> {
        #[inline]
        fn get(self, i: usize) -> RComplex {
            match self {
                Self::Complex(v) => v[i],
                Self::Real(v) => RComplex {
                    r: v.get(i),
                    i: 0.0,
                },
            }
        }
    }

    let entries = |id| {
        heap.object(id)
            .ok_or(EvalError::TypeError("invalid matrix operand"))
    };
    let a = entries(pair[0])?;
    let b = entries(pair[1])?;
    let count = rows
        .checked_mul(columns)
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    fn allocate<T>(heap: &Heap, count: usize) -> Result<Vec<T>, EvalError> {
        heap.check_numerical_limits()?;
        heap.check_allocation(count, size_of::<T>())?;
        if count > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<T>() {
            return Err(EvalError::TypeError("allocation is too large"));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("memory limit exceeded"))?;
        Ok(values)
    }
    // These are strides in the original column-major storage. The
    // transpose in crossprod and tcrossprod does not conjugate.
    let (ai, ak) = if op == CROSSPROD {
        (inner, 1)
    } else {
        (1, rows)
    };
    let (bj, bk) = if op == TCROSSPROD {
        (1, columns)
    } else {
        (inner, 1)
    };
    if matches!(a, RObject::Complex(_)) || matches!(b, RObject::Complex(_)) {
        fn to_complex(obj: &RObject) -> ComplexView<'_> {
            match obj {
                RObject::Complex(v) => ComplexView::Complex(v),
                RObject::Real(v) => ComplexView::Real(RealView::Real(v)),
                RObject::Logical(v) | RObject::Integer(v) => ComplexView::Real(RealView::Int(v)),
                _ => unreachable!("validated complex matrix operand"),
            }
        }
        let av = to_complex(a);
        let bv = to_complex(b);
        let mut out = allocate(heap, count)?;
        for col in 0..columns {
            let right = col * bj;
            for row in 0..rows {
                let left = row * ai;
                let mut sum = RComplex { r: 0., i: 0. };
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + K_BLOCK).min(inner);
                    for k in k0..k1 {
                        let product = arithmetic::complex_ops::multiply(
                            av.get(left + k * ak),
                            bv.get(right + k * bk),
                        );
                        sum.r += product.r;
                        sum.i += product.i;
                    }
                    k0 = k1;
                }
                out.push(sum);
            }
        }
        return Ok(RObject::Complex(out));
    }

    if let (RObject::Real(av), RObject::Real(bv)) = (a, b) {
        let mut out = allocate(heap, count)?;
        out.resize(count, 0.0);
        let symmetric =
            pair[0] == pair[1] && rows == columns && matches!(op, CROSSPROD | TCROSSPROD);
        let use_symmetry = symmetric && !av.iter().fold(false, |seen, x| seen | x.is_nan());
        matrix_product_real(
            heap,
            op,
            av,
            bv,
            MatMulSpec {
                rows,
                inner,
                columns,
                symmetric: use_symmetry,
                k_block: K_BLOCK,
            },
            &mut out,
        )?;
        return Ok(RObject::Real(out));
    }

    fn to_real(obj: &RObject) -> RealView<'_> {
        match obj {
            RObject::Real(v) => RealView::Real(v),
            RObject::Logical(v) | RObject::Integer(v) => RealView::Int(v),
            _ => unreachable!("validated real matrix operand"),
        }
    }
    let av = to_real(a);
    let bv = to_real(b);
    let mut out = allocate(heap, count)?;
    for col in 0..columns {
        let right = col * bj;
        for row in 0..rows {
            let left = row * ai;
            let mut sum = 0.;
            let mut k0 = 0;
            while k0 < inner {
                heap.check_numerical_limits()?;
                let k1 = (k0 + K_BLOCK).min(inner);
                for k in k0..k1 {
                    sum = blas_madd(av.get(left + k * ak), bv.get(right + k * bk), sum);
                }
                k0 = k1;
            }
            out.push(sum);
        }
    }
    Ok(RObject::Real(out))
}

struct MatMulSpec {
    rows: usize,
    inner: usize,
    columns: usize,
    symmetric: bool,
    k_block: usize,
}

fn matrix_product_real(
    heap: &Heap,
    op: PrimitiveId,
    a: &[f64],
    b: &[f64],
    spec: MatMulSpec,
    out: &mut [f64],
) -> Result<(), EvalError> {
    let MatMulSpec {
        rows,
        inner,
        columns,
        symmetric,
        k_block,
    } = spec;
    if rows == 0 || columns == 0 {
        return Ok(());
    }
    let rows4 = (rows / 4) * 4;
    let cols4 = (columns / 4) * 4;

    // On arm64 reuse the wide matrix kernel for larger symmetric
    // products. Bound the optional transpose and use the direct path
    // under a memory cap. All dot products retain the same k order.
    let transpose;
    let (op, a) = if cfg!(target_arch = "aarch64")
        && symmetric
        && op == CROSSPROD
        && rows >= 48
        && inner >= 32
        && a.len() <= 512 * 1024
        && heap.limits.memory_cap_bytes.is_none()
    {
        let mut data = vec![0.0; a.len()];
        for row in (0..rows).step_by(16) {
            heap.check_numerical_limits()?;
            for k in 0..inner {
                for r in row..(row + 16).min(rows) {
                    data[k * rows + r] = a[r * inner + k];
                }
            }
        }
        transpose = data;
        (MATRIX_MULT, transpose.as_slice())
    } else {
        (op, a)
    };

    if op == CROSSPROD {
        // Both operands are contiguous along `inner`. Use 4x4 register tiles
        // keeping exact `k = 0..inner` accumulation order.
        let mut jj = 0;
        while jj < cols4 {
            let b0 = &b[jj * inner..][..inner];
            let b1 = &b[(jj + 1) * inner..][..inner];
            let b2 = &b[(jj + 2) * inner..][..inner];
            let b3 = &b[(jj + 3) * inner..][..inner];
            let ii_end = if symmetric { jj + 4 } else { rows4 };
            let mut ii = 0;
            while ii < ii_end {
                let a0 = &a[ii * inner..][..inner];
                let a1 = &a[(ii + 1) * inner..][..inner];
                let a2 = &a[(ii + 2) * inner..][..inner];
                let a3 = &a[(ii + 3) * inner..][..inner];
                let (mut c00, mut c10, mut c20, mut c30) = (0.0, 0.0, 0.0, 0.0);
                let (mut c01, mut c11, mut c21, mut c31) = (0.0, 0.0, 0.0, 0.0);
                let (mut c02, mut c12, mut c22, mut c32) = (0.0, 0.0, 0.0, 0.0);
                let (mut c03, mut c13, mut c23, mut c33) = (0.0, 0.0, 0.0, 0.0);
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    let len = k1 - k0;
                    let sa0 = &a0[k0..k1];
                    let sa1 = &a1[k0..k1];
                    let sa2 = &a2[k0..k1];
                    let sa3 = &a3[k0..k1];
                    let sb0 = &b0[k0..k1];
                    let sb1 = &b1[k0..k1];
                    let sb2 = &b2[k0..k1];
                    let sb3 = &b3[k0..k1];
                    for k in 0..len {
                        let x0 = sa0[k];
                        let x1 = sa1[k];
                        let x2 = sa2[k];
                        let x3 = sa3[k];
                        let y0 = sb0[k];
                        let y1 = sb1[k];
                        let y2 = sb2[k];
                        let y3 = sb3[k];
                        c00 = blas_madd(x0, y0, c00);
                        c10 = blas_madd(x1, y0, c10);
                        c20 = blas_madd(x2, y0, c20);
                        c30 = blas_madd(x3, y0, c30);
                        c01 = blas_madd(x0, y1, c01);
                        c11 = blas_madd(x1, y1, c11);
                        c21 = blas_madd(x2, y1, c21);
                        c31 = blas_madd(x3, y1, c31);
                        c02 = blas_madd(x0, y2, c02);
                        c12 = blas_madd(x1, y2, c12);
                        c22 = blas_madd(x2, y2, c22);
                        c32 = blas_madd(x3, y2, c32);
                        c03 = blas_madd(x0, y3, c03);
                        c13 = blas_madd(x1, y3, c13);
                        c23 = blas_madd(x2, y3, c23);
                        c33 = blas_madd(x3, y3, c33);
                    }
                    k0 = k1;
                }
                let cols = [
                    [c00, c10, c20, c30],
                    [c01, c11, c21, c31],
                    [c02, c12, c22, c32],
                    [c03, c13, c23, c33],
                ];
                for (dc, vals) in cols.iter().enumerate() {
                    let base = (jj + dc) * rows + ii;
                    out[base..base + 4].copy_from_slice(vals);
                }
                if symmetric && ii < jj {
                    for dc in 0..4 {
                        for dr in 0..4 {
                            out[(ii + dr) * rows + (jj + dc)] = cols[dc][dr];
                        }
                    }
                }
                ii += 4;
            }
            if !symmetric {
                for row in rows4..rows {
                    let a_row = &a[row * inner..][..inner];
                    let [mut c0, mut c1, mut c2, mut c3] = [0.0; 4];
                    let mut k0 = 0;
                    while k0 < inner {
                        heap.check_numerical_limits()?;
                        let k1 = (k0 + k_block).min(inner);
                        let len = k1 - k0;
                        let sa = &a_row[k0..k1];
                        let sb0 = &b0[k0..k1];
                        let sb1 = &b1[k0..k1];
                        let sb2 = &b2[k0..k1];
                        let sb3 = &b3[k0..k1];
                        for k in 0..len {
                            let x = sa[k];
                            c0 = blas_madd(x, sb0[k], c0);
                            c1 = blas_madd(x, sb1[k], c1);
                            c2 = blas_madd(x, sb2[k], c2);
                            c3 = blas_madd(x, sb3[k], c3);
                        }
                        k0 = k1;
                    }
                    out[jj * rows + row] = c0;
                    out[(jj + 1) * rows + row] = c1;
                    out[(jj + 2) * rows + row] = c2;
                    out[(jj + 3) * rows + row] = c3;
                }
            }
            jj += 4;
        }
        for col in cols4..columns {
            let b_col = &b[col * inner..][..inner];
            let row_end = if symmetric { col + 1 } else { rows };
            for row in 0..row_end {
                let a_row = &a[row * inner..][..inner];
                let mut sum = 0.0;
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    let len = k1 - k0;
                    let sa = &a_row[k0..k1];
                    let sb = &b_col[k0..k1];
                    for k in 0..len {
                        sum = blas_madd(sa[k], sb[k], sum);
                    }
                    k0 = k1;
                }
                out[col * rows + row] = sum;
                if symmetric && row < col {
                    out[row * rows + col] = sum;
                }
            }
        }
        return Ok(());
    }

    if op == MATRIX_MULT {
        let mut jj = 0;
        while jj < cols4 {
            let b0 = &b[jj * inner..][..inner];
            let b1 = &b[(jj + 1) * inner..][..inner];
            let b2 = &b[(jj + 2) * inner..][..inner];
            let b3 = &b[(jj + 3) * inner..][..inner];
            let mut ii = 0;
            let limit = if symmetric { jj + 4 } else { rows4 };
            // Use the wider register file on arm64 for eight rows at a
            // time. Each lane still visits the inner dimension in order.
            #[cfg(target_arch = "aarch64")]
            while ii + 8 <= limit {
                let mut tile = [[0.0; 8]; 4];
                for k0 in (0..inner).step_by(k_block) {
                    heap.check_numerical_limits()?;
                    let end = (k0 + k_block).min(inner);
                    for k in k0..end {
                        let x = &a[k * rows + ii..][..8];
                        for (col, y) in tile.iter_mut().zip([b0[k], b1[k], b2[k], b3[k]]) {
                            for lane in 0..8 {
                                col[lane] = blas_madd(x[lane], y, col[lane]);
                            }
                        }
                    }
                }
                for (j, col) in tile.iter().enumerate() {
                    out[(jj + j) * rows + ii..][..8].copy_from_slice(col);
                }
                ii += 8;
            }
            while ii < limit {
                let (mut c00, mut c10, mut c20, mut c30) = (0.0, 0.0, 0.0, 0.0);
                let (mut c01, mut c11, mut c21, mut c31) = (0.0, 0.0, 0.0, 0.0);
                let (mut c02, mut c12, mut c22, mut c32) = (0.0, 0.0, 0.0, 0.0);
                let (mut c03, mut c13, mut c23, mut c33) = (0.0, 0.0, 0.0, 0.0);
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    for k in k0..k1 {
                        let a_col = &a[k * rows + ii..k * rows + ii + 4];
                        let x0 = a_col[0];
                        let x1 = a_col[1];
                        let x2 = a_col[2];
                        let x3 = a_col[3];
                        let y0 = b0[k];
                        let y1 = b1[k];
                        let y2 = b2[k];
                        let y3 = b3[k];
                        c00 = blas_madd(x0, y0, c00);
                        c10 = blas_madd(x1, y0, c10);
                        c20 = blas_madd(x2, y0, c20);
                        c30 = blas_madd(x3, y0, c30);
                        c01 = blas_madd(x0, y1, c01);
                        c11 = blas_madd(x1, y1, c11);
                        c21 = blas_madd(x2, y1, c21);
                        c31 = blas_madd(x3, y1, c31);
                        c02 = blas_madd(x0, y2, c02);
                        c12 = blas_madd(x1, y2, c12);
                        c22 = blas_madd(x2, y2, c22);
                        c32 = blas_madd(x3, y2, c32);
                        c03 = blas_madd(x0, y3, c03);
                        c13 = blas_madd(x1, y3, c13);
                        c23 = blas_madd(x2, y3, c23);
                        c33 = blas_madd(x3, y3, c33);
                    }
                    k0 = k1;
                }
                out[jj * rows + ii..jj * rows + ii + 4].copy_from_slice(&[c00, c10, c20, c30]);
                out[(jj + 1) * rows + ii..(jj + 1) * rows + ii + 4]
                    .copy_from_slice(&[c01, c11, c21, c31]);
                out[(jj + 2) * rows + ii..(jj + 2) * rows + ii + 4]
                    .copy_from_slice(&[c02, c12, c22, c32]);
                out[(jj + 3) * rows + ii..(jj + 3) * rows + ii + 4]
                    .copy_from_slice(&[c03, c13, c23, c33]);
                ii += 4;
            }
            if symmetric {
                for dc in 0..4 {
                    for r in 0..jj {
                        out[r * rows + jj + dc] = out[(jj + dc) * rows + r];
                    }
                }
                jj += 4;
                continue;
            }
            for row in rows4..rows {
                let [mut c0, mut c1, mut c2, mut c3] = [0.0; 4];
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    for k in k0..k1 {
                        let x = a[k * rows + row];
                        c0 = blas_madd(x, b0[k], c0);
                        c1 = blas_madd(x, b1[k], c1);
                        c2 = blas_madd(x, b2[k], c2);
                        c3 = blas_madd(x, b3[k], c3);
                    }
                    k0 = k1;
                }
                out[jj * rows + row] = c0;
                out[(jj + 1) * rows + row] = c1;
                out[(jj + 2) * rows + row] = c2;
                out[(jj + 3) * rows + row] = c3;
            }
            jj += 4;
        }
        for col in cols4..columns {
            let b_col = &b[col * inner..][..inner];
            for row in 0..rows {
                let mut sum = 0.0;
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    for k in k0..k1 {
                        sum = blas_madd(a[k * rows + row], b_col[k], sum);
                    }
                    k0 = k1;
                }
                out[col * rows + row] = sum;
                if symmetric && row < cols4 {
                    out[row * rows + col] = sum;
                }
            }
        }
        return Ok(());
    }

    // TCROSSPROD: both A (rows x inner) and B (columns x inner) are contiguous
    // along their output margins.
    let mut jj = 0;
    while jj < cols4 {
        let ii_end = if symmetric { jj + 4 } else { rows4 };
        let mut ii = 0;
        while ii < ii_end {
            let (mut c00, mut c10, mut c20, mut c30) = (0.0, 0.0, 0.0, 0.0);
            let (mut c01, mut c11, mut c21, mut c31) = (0.0, 0.0, 0.0, 0.0);
            let (mut c02, mut c12, mut c22, mut c32) = (0.0, 0.0, 0.0, 0.0);
            let (mut c03, mut c13, mut c23, mut c33) = (0.0, 0.0, 0.0, 0.0);
            let mut k0 = 0;
            while k0 < inner {
                heap.check_numerical_limits()?;
                let k1 = (k0 + k_block).min(inner);
                for k in k0..k1 {
                    let a_col = &a[k * rows + ii..k * rows + ii + 4];
                    let b_col = &b[k * columns + jj..k * columns + jj + 4];
                    let x0 = a_col[0];
                    let x1 = a_col[1];
                    let x2 = a_col[2];
                    let x3 = a_col[3];
                    let y0 = b_col[0];
                    let y1 = b_col[1];
                    let y2 = b_col[2];
                    let y3 = b_col[3];
                    c00 = blas_madd(x0, y0, c00);
                    c10 = blas_madd(x1, y0, c10);
                    c20 = blas_madd(x2, y0, c20);
                    c30 = blas_madd(x3, y0, c30);
                    c01 = blas_madd(x0, y1, c01);
                    c11 = blas_madd(x1, y1, c11);
                    c21 = blas_madd(x2, y1, c21);
                    c31 = blas_madd(x3, y1, c31);
                    c02 = blas_madd(x0, y2, c02);
                    c12 = blas_madd(x1, y2, c12);
                    c22 = blas_madd(x2, y2, c22);
                    c32 = blas_madd(x3, y2, c32);
                    c03 = blas_madd(x0, y3, c03);
                    c13 = blas_madd(x1, y3, c13);
                    c23 = blas_madd(x2, y3, c23);
                    c33 = blas_madd(x3, y3, c33);
                }
                k0 = k1;
            }
            let cols = [
                [c00, c10, c20, c30],
                [c01, c11, c21, c31],
                [c02, c12, c22, c32],
                [c03, c13, c23, c33],
            ];
            for (dc, vals) in cols.iter().enumerate() {
                let base = (jj + dc) * rows + ii;
                out[base..base + 4].copy_from_slice(vals);
            }
            if symmetric && ii < jj {
                for dc in 0..4 {
                    for dr in 0..4 {
                        out[(ii + dr) * rows + (jj + dc)] = cols[dc][dr];
                    }
                }
            }
            ii += 4;
        }
        if !symmetric {
            for row in rows4..rows {
                let [mut c0, mut c1, mut c2, mut c3] = [0.0; 4];
                let mut k0 = 0;
                while k0 < inner {
                    heap.check_numerical_limits()?;
                    let k1 = (k0 + k_block).min(inner);
                    for k in k0..k1 {
                        let x = a[k * rows + row];
                        let b_col = &b[k * columns + jj..k * columns + jj + 4];
                        c0 = blas_madd(x, b_col[0], c0);
                        c1 = blas_madd(x, b_col[1], c1);
                        c2 = blas_madd(x, b_col[2], c2);
                        c3 = blas_madd(x, b_col[3], c3);
                    }
                    k0 = k1;
                }
                out[jj * rows + row] = c0;
                out[(jj + 1) * rows + row] = c1;
                out[(jj + 2) * rows + row] = c2;
                out[(jj + 3) * rows + row] = c3;
            }
        }
        jj += 4;
    }
    for col in cols4..columns {
        let row_end = if symmetric { col + 1 } else { rows };
        for row in 0..row_end {
            let mut sum = 0.0;
            let mut k0 = 0;
            while k0 < inner {
                heap.check_numerical_limits()?;
                let k1 = (k0 + k_block).min(inner);
                for k in k0..k1 {
                    sum = blas_madd(a[k * rows + row], b[k * columns + col], sum);
                }
                k0 = k1;
            }
            out[col * rows + row] = sum;
            if symmetric && row < col {
                out[row * rows + col] = sum;
            }
        }
    }
    Ok(())
}

pub fn matrix_ops_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let dims_of = |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> Option<(usize, usize)> {
        get_attrib(heap, interner, v, "dim").and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            Some(RObject::Real(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            _ => None,
        })
    };
    if op == MAXCOL {
        return max_col(heap, interner, args, caller_env);
    }

    let roots = heap.eval.eval_roots.frame();
    let operands = eval_matrix_operands(&roots, heap, interner, args, caller_env)?;
    let min_nargs = if op == MATRIX_MULT { 2 } else { 1 };
    if operands.len() < min_nargs {
        let generic = match op {
            MATRIX_MULT => "%*%",
            CROSSPROD => "crossprod",
            TCROSSPROD => "tcrossprod",
            _ => "matrixOps",
        };
        let count = operands.len();
        return Err(EvalError::Condition(format!(
            "{} argument{} passed to '{}' which requires at least {}",
            count,
            if count == 1 { "" } else { "s" },
            generic,
            min_nargs
        ))
        .into());
    }

    // GNU do_matprod is a member of the matrixOps group: with a classed
    // operand it dispatches `%*%.class`/`matrixOps.class` before the numeric
    // fallback, and crossprod/tcrossprod share the same dispatch path. The
    // already-evaluated operands are wrapped in pre-forced promises, matching
    // DispatchGroup's PRVALUE reuse.
    if let Some(value) =
        dispatch::group_method(heap, interner, "matrixOps", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands.len() > 2 {
        let generic = match op {
            MATRIX_MULT => "%*%",
            CROSSPROD => "crossprod",
            TCROSSPROD => "tcrossprod",
            _ => "matrixOps",
        };
        signal_warning(
            heap,
            interner,
            &format!("more than 2 arguments passed to default method of '{generic}'"),
            caller_env,
        )?;
    }

    // do_matprod validates both inputs after matrixOps dispatch. Only the
    // optional second cross-product operand can default to the first.
    for (i, &operand) in operands.iter().take(2).enumerate() {
        if i == 1 && op != MATRIX_MULT && operand == ValueId::NIL {
            continue;
        }
        if !matches!(
            heap.object(operand),
            Some(
                RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_) | RObject::Complex(_)
            )
        ) || is_factor(heap, interner, operand)
        {
            return Err(
                EvalError::TypeError("requires numeric/complex matrix/vector arguments").into(),
            );
        }
        if let Some((rows, cols)) = dims_of(heap, interner, operand)
            && rows.checked_mul(cols) != vector_length(heap, operand)
        {
            return Err(EvalError::TypeError("non-conformable arguments").into());
        }
    }
    if op == MATRIX_MULT {
        // GNU's vector promotion exactly: two dimensionless operands are
        // row-by-column and must have the same length. Against a matrix a
        // dimensionless operand takes whichever orientation is conformable,
        // trying the ordinary row/column reading before the transposed one.
        let d1 = dims_of(heap, interner, operands[0]);
        let d2 = dims_of(heap, interner, operands[1]);
        let n1 = vector_length(heap, operands[0]).ok_or(EvalError::TypeError(
            "matrix multiplication requires matrices",
        ))?;
        let n2 = vector_length(heap, operands[1]).ok_or(EvalError::TypeError(
            "matrix multiplication requires matrices",
        ))?;
        let ((ar, ac), (br, bc)) = match (d1, d2) {
            (Some(a), Some(b)) => (a, b),
            (None, None) => {
                if n1 == 1 && n2 != 1 {
                    ((1, 1), (1, n2))
                } else {
                    ((1, n1), (n2, 1))
                }
            }
            (None, Some((braw, bcaw))) => {
                if n1 == braw {
                    ((1, n1), (braw, bcaw))
                } else if braw == 1 {
                    ((n1, 1), (braw, bcaw))
                } else {
                    ((1, n1), (braw, bcaw))
                }
            }
            (Some((araw, acaw)), None) => {
                if n2 == acaw {
                    ((araw, acaw), (n2, 1))
                } else if acaw == 1 {
                    ((araw, acaw), (1, n2))
                } else {
                    ((araw, acaw), (n2, 1))
                }
            }
        };
        if ac != br {
            return Err(EvalError::TypeError("non-conformable arguments").into());
        }
        let attach_matmul_dimnames = |heap: &mut Heap,
                                      interner: &mut SymbolInterner,
                                      shaped: ValueId,
                                      lhs: ValueId,
                                      rhs: ValueId,
                                      d1_some: bool,
                                      d2_some: bool|
         -> EvalResult {
            let extract_margin = |heap: &Heap,
                                  interner: &SymbolInterner,
                                  v: ValueId,
                                  margin: usize|
             -> (Option<ValueId>, Option<String>) {
                let Some(dn) = get_attrib(heap, interner, v, "dimnames") else {
                    return (None, None);
                };
                let el = match heap.object(dn) {
                    Some(RObject::List(parts)) => {
                        let c = parts.get(margin).copied().unwrap_or(ValueId::NIL);
                        if c != ValueId::NIL && !matches!(heap.object(c), Some(RObject::Nil)) {
                            Some(c)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let nm =
                    get_attrib(heap, interner, dn, "names").and_then(|ns| match heap.object(ns) {
                        Some(RObject::String(vals)) => vals
                            .get(margin)
                            .map(|s| interner.string_text(*s).to_string())
                            .filter(|s| !s.is_empty()),
                        _ => None,
                    });
                (el, nm)
            };
            let (rn, r_dn_name) = if d1_some {
                extract_margin(heap, interner, lhs, 0)
            } else if ar == n1 && ac == 1 {
                // 1-D array promoted to column vector contributes its dimname to rows.
                extract_margin(heap, interner, lhs, 0)
            } else {
                (None, None)
            };
            let (cn, c_dn_name) = if d2_some {
                extract_margin(heap, interner, rhs, 1)
            } else if br == 1 && bc == n2 {
                // 1-D array promoted to row vector contributes its dimname to cols.
                extract_margin(heap, interner, rhs, 0)
            } else {
                (None, None)
            };
            if rn.is_none() && cn.is_none() && r_dn_name.is_none() && c_dn_name.is_none() {
                return Ok(shaped);
            }
            let mut dn = heap.alloc(RObject::List(vec![
                rn.unwrap_or(ValueId::NIL),
                cn.unwrap_or(ValueId::NIL),
            ]));
            if r_dn_name.is_some() || c_dn_name.is_some() {
                let dn_names = heap.alloc(RObject::String(vec![
                    interner.intern_string(r_dn_name.as_deref().unwrap_or("")),
                    interner.intern_string(c_dn_name.as_deref().unwrap_or("")),
                ]));
                dn = copy_with_attrib(heap, interner, dn, "names", dn_names)
                    .map_err(RSignal::from)?;
            }
            copy_with_attrib(heap, interner, shaped, "dimnames", dn).map_err(RSignal::from)
        };
        let product = matrix_product(heap, op, [operands[0], operands[1]], (ar, ac, bc))?;
        let result = heap.alloc(product);
        let dim_vec = heap.alloc(RObject::Integer(vec![ar as i32, bc as i32]));
        let shaped =
            copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
        return attach_matmul_dimnames(
            heap,
            interner,
            shaped,
            operands[0],
            operands[1],
            d1.is_some(),
            d2.is_some(),
        );
    }

    // crossprod(x) = t(x) %*% x ; tcrossprod(x) = x %*% t(x)
    // GNU's two-argument forms exactly: crossprod(x, y) is t(x) %*% y and
    // tcrossprod(x, y) is x %*% t(y) — the transpose folding into the
    // indexing rather than materializing.
    if operands.len() >= 2 {
        let pair = [operands[0], operands[1]];
        if pair[1] != ValueId::NIL {
            // GNU's coherence-driven promotion exactly: dimensionless
            // operands coerce to the orientation answering a conformable
            // product — the column vector first, the row vector when the
            // column reading cannot multiply.
            let len_of = |heap: &Heap, v: ValueId| vector_length(heap, v).unwrap_or(0);
            let raw_dims = |heap: &Heap,
                            interner: &SymbolInterner,
                            v: ValueId|
             -> Option<(usize, usize)> { dims_of(heap, interner, v) };
            let n1 = len_of(heap, pair[0]);
            let n2 = len_of(heap, pair[1]);
            let mut da = raw_dims(heap, interner, pair[0]).unwrap_or((n1, 1));
            let mut db = raw_dims(heap, interner, pair[1]).unwrap_or((n2, 1));
            let conform = |da: (usize, usize), db: (usize, usize)| {
                if op == CROSSPROD {
                    da.0 == db.0
                } else {
                    da.1 == db.1
                }
            };
            if !conform(da, db) && raw_dims(heap, interner, pair[0]).is_none() {
                let alt = (1, n1);
                if conform(alt, db) {
                    da = alt;
                }
            }
            if !conform(da, db) && raw_dims(heap, interner, pair[1]).is_none() {
                let alt = (1, n2);
                if conform(da, alt) {
                    db = alt;
                }
            }
            let (ar, ac) = da;
            let (br, bc) = db;
            // crossprod: inner index rows of x vs rows of y — ar == br.
            // tcrossprod: inner index cols of x vs cols of y — ac == bc.
            let (inner, out_r, out_c) = if op == CROSSPROD {
                if ar != br {
                    return Err(EvalError::TypeError("non-conformable arguments").into());
                }
                (ar, ac, bc)
            } else {
                if ac != bc {
                    return Err(EvalError::TypeError("non-conformable arguments").into());
                }
                (ac, ar, br)
            };
            let product = matrix_product(heap, op, pair, (out_r, inner, out_c))?;
            let result = heap.alloc(product);
            let dim_vec = heap.alloc(RObject::Integer(vec![out_r as i32, out_c as i32]));
            let shaped =
                copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
            return crossprod_dimnames(heap, interner, shaped, pair[0], Some(pair[1]), op);
        }
    }
    let operands = [operands[0]];
    // GNU's vector promotion exactly: dimensionless input reads as the
    // n×1 column vector — crossprod answering the 1×1 sum of squares,
    // tcrossprod the n×n outer product.
    let (nr, nc) = match dims_of(heap, interner, operands[0]) {
        Some(d) => d,
        None => {
            let n = vector_length(heap, operands[0])
                .ok_or(EvalError::TypeError("crossprod requires a matrix"))?;
            (n, 1)
        }
    };
    let (out_dim, inner) = if op == CROSSPROD { (nc, nr) } else { (nr, nc) };
    let product = matrix_product(heap, op, [operands[0]; 2], (out_dim, inner, out_dim))?;
    let result = heap.alloc(product);
    let dim_vec = heap.alloc(RObject::Integer(vec![out_dim as i32, out_dim as i32]));
    let shaped = copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
    crossprod_dimnames(heap, interner, shaped, operands[0], None, op)
}
