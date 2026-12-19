use super::bind::{bind_language_cell, bind_operand_length};
use super::*;

pub(super) fn bind_matrix(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
    tags: &[Option<String>],
    caller_env: ValueId,
) -> EvalResult {
    // GNU bind.c computes EXPRSXP as the bind summit and then rejects it:
    // expression vectors never enter the atomic or list matrix lanes.
    if operands
        .iter()
        .any(|operand| matches!(heap.object(*operand), Some(RObject::Expression(_))))
    {
        return Err(EvalError::Condition(
            "cannot create a matrix from type 'expression'".to_string(),
        )
        .into());
    }
    // Highest rank across operands decides the matrix type.
    let mut rank = 0u8;
    for operand in operands {
        rank = rank.max(match heap.object(*operand) {
            // GNU bind.c's AnswerType hierarchy exactly: raw is the lowest
            // atomic rung, then logical, integer, real, complex and
            // character. The numeric ranks here are decision labels, not
            // storage widths.
            Some(RObject::Raw(_)) => 1,
            Some(RObject::Logical(_)) => 2,
            Some(RObject::Integer(_)) => 3,
            Some(RObject::Real(_)) => 4,
            Some(RObject::Complex(_)) => 5,
            Some(RObject::String(_)) => 6,
            // VECSXP sits above character in GNU bind.c's AnswerType
            // hierarchy: any list operand makes the bind a list matrix.
            Some(RObject::List(_)) => 7,
            // LANGSXP/LISTSXP and every otherwise unsupported object fall
            // through AnswerType's default lane into VECSXP. Symbols are
            // scalar cells; calls and pairlists measure their chains.
            Some(
                RObject::Symbol { .. }
                | RObject::Pairlist { .. }
                | RObject::Language { .. }
                | RObject::Closure { .. }
                | RObject::Environment { .. }
                | RObject::Primitive(_)
                | RObject::Bytecode(_)
                | RObject::External(_)
                | RObject::WeakRef { .. }
                | RObject::S4Object,
            ) => 7,
            _ => 0,
        });
    }
    // GNU's matrix-aware arrangement exactly — a matrix operand
    // contributes its own column count to cbind and its own row count to
    // rbind rather than flattening into a single margin exactly as the
    // dimension rules arrange.
    // orientation-aware exactly as GNU — vectors bind as single columns
    // in cbind and single rows in rbind regardless of their length
    let operand_shape =
        |heap: &Heap, interner: &SymbolInterner, operand: ValueId| -> (usize, usize) {
            if let Some(dim_id) = get_attrib(heap, interner, operand, "dim")
                && let Some(RObject::Integer(dims)) = heap.object(dim_id)
                && dims.len() == 2
            {
                return (dims[0].max(0) as usize, dims[1].max(0) as usize);
            }
            let len = bind_operand_length(heap, operand);
            if op == CBIND { (len, 1) } else { (1, len) }
        };
    let mut shapes: Vec<(usize, usize)> = operands
        .iter()
        .map(|o| operand_shape(heap, interner, *o))
        .collect();
    // GNU's bind.c shape rules: matrix operands fix the shared margin and
    // must agree on it; without matrices the longest vector sets it, and a
    // vector whose length does not divide it draws the recycling warning.
    let is_matrix_operand: Vec<bool> = operands
        .iter()
        .map(|o| {
            get_attrib(heap, interner, *o, "dim").is_some_and(
                |d| matches!(heap.object(d), Some(RObject::Integer(v)) if v.len() == 2),
            )
        })
        .collect();
    let shared_margin = |shape: &(usize, usize)| if op == CBIND { shape.0 } else { shape.1 };
    let mut matrix_margin: Option<usize> = None;
    for (index, shape) in shapes.iter().enumerate() {
        if !is_matrix_operand[index] {
            continue;
        }
        let margin = shared_margin(shape);
        match matrix_margin {
            None => matrix_margin = Some(margin),
            Some(expected) if expected != margin => {
                let what = if op == CBIND { "rows" } else { "columns" };
                return Err(EvalError::Condition(format!(
                    "number of {what} of matrices must match (see arg {})",
                    index + 1
                ))
                .into());
            }
            Some(_) => {}
        }
    }
    let common =
        matrix_margin.unwrap_or_else(|| shapes.iter().map(shared_margin).max().unwrap_or(0));
    for (index, shape) in shapes.iter().enumerate() {
        let len = shared_margin(shape);
        if !is_matrix_operand[index] && len > 0 && (!common.is_multiple_of(len) || len > common) {
            let what = if op == CBIND { "rows" } else { "columns" };
            signal_warning(
                heap,
                interner,
                &format!(
                    "number of {what} of result is not a multiple of vector length (arg {})",
                    index + 1
                ),
                caller_env,
            )?;
            // GNU bind.c warns once per matrix bind. rbind.data.frame
            // emits its own warning for each mismatched argument.
            break;
        }
    }
    // A matrix with zero cells still fixes the shared margin. Only
    // zero-length vectors drop out when any shared extent is positive.
    // Keep the original indices for diagnostics, names and type promotion.
    if shapes.iter().any(|shape| shared_margin(shape) > 0) {
        for (shape, &matrix) in shapes.iter_mut().zip(&is_matrix_operand) {
            if !matrix && shared_margin(shape) == 0 {
                *shape = (0, 0);
            }
        }
    }
    let bound = shapes
        .iter()
        .map(|&(r, c)| if op == CBIND { c } else { r })
        .try_fold(0usize, usize::checked_add)
        .filter(|&n| n <= i32::MAX as usize)
        .ok_or(EvalError::TypeError("matrix dimension too large"))?;
    let (nrow, ncol) = if op == CBIND {
        (common, bound)
    } else {
        (bound, common)
    };
    let total = common
        .checked_mul(bound)
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    // A zero extent on one axis does not limit the other. Admit both
    // the axis map and the temporary cell storage before allocating.
    let axis_bytes = size_of::<(usize, usize)>() + size_of::<r_core::intern::InternedStr>();
    let cell_bytes = size_of::<u8>()
        + 2 * size_of::<i32>()
        + size_of::<f64>()
        + size_of::<r_core::object::RComplex>()
        + size_of::<String>()
        + size_of::<(ValueId, usize)>();
    heap.check_allocation(bound, axis_bytes)?;
    heap.check_allocation(total, cell_bytes)?;
    let limit = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);
    if bound > limit / axis_bytes || total > (limit - bound * axis_bytes) / cell_bytes {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    // The column map for cbind exactly — output column j reads operand k's
    // local column m through the accumulated map.
    let mut col_map: Vec<(usize, usize)> = Vec::new();
    if op == CBIND {
        for (k, (_, c)) in shapes.iter().enumerate() {
            for m in 0..*c {
                col_map.push((k, m));
            }
        }
    }
    // rbind's mirrored arrangement exactly — output row i reads operand
    // k's local row m through the accumulated map.
    let mut row_map: Vec<(usize, usize)> = Vec::new();
    if op != CBIND {
        for (k, (r, _)) in shapes.iter().enumerate() {
            for m in 0..*r {
                row_map.push((k, m));
            }
        }
    }
    // Element extraction with recycling — column-major output arranged by
    // orientation exactly as GNU's recycling fill. Every extraction keeps
    // the source value in each atomic lane so the result mode can coerce
    // exactly once after the result type has been decided.
    let cell = |heap: &Heap,
                operand: ValueId,
                row: usize|
     -> (i32, f64, r_core::object::RComplex, u8, String) {
        let len = bind_operand_length(heap, operand);
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        let nan_complex = r_core::object::RComplex {
            r: f64::NAN,
            i: f64::NAN,
        };
        if len == 0 {
            // Zero-extent matrices never touch their elements — the total
            // element count is zero — so this path is unreachable in exact
            // GNU shape; the guard documents the invariant.
            return (
                r_core::object::NA_INTEGER,
                na_real,
                r_core::object::RComplex { r: na_real, i: 0.0 },
                0,
                "NA".to_string(),
            );
        }
        let idx = row % len;
        match heap.object(operand) {
            Some(RObject::Integer(vals)) => {
                let v = vals.get(idx).copied().unwrap_or(r_core::object::NA_INTEGER);
                let missing = v == r_core::object::NA_INTEGER;
                let r = if missing { na_real } else { v as f64 };
                (
                    v,
                    r,
                    // GNU's ComplexFromInteger/Logical: an NA source has
                    // the NA payload in the real part and a zero imaginary
                    // part; NA_TO_COMPLEX_NA is not defined in GNU's build.
                    r_core::object::RComplex { r, i: 0.0 },
                    v.max(0).min(u8::MAX as i32) as u8,
                    if missing {
                        "\0NA".to_string()
                    } else {
                        v.to_string()
                    },
                )
            }
            Some(RObject::Logical(vals)) => {
                let v = vals.get(idx).copied().unwrap_or(r_core::object::NA_INTEGER);
                let missing = v == r_core::object::NA_INTEGER;
                let r = if missing { na_real } else { v as f64 };
                (
                    v,
                    r,
                    r_core::object::RComplex { r, i: 0.0 },
                    v.max(0).min(u8::MAX as i32) as u8,
                    if missing {
                        "\0NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    },
                )
            }
            Some(RObject::Real(vals)) => {
                let v = vals.get(idx).copied().unwrap_or(f64::NAN);
                let s = if v.to_bits() == r_core::object::NA_REAL_BITS {
                    "\0NA".to_string()
                } else {
                    r_core::print::format_real(v)
                };
                (
                    0,
                    v,
                    // GNU's ComplexFromReal preserves NaN in the real part
                    // as NaN+0i and NA as NA+0i exactly.
                    r_core::object::RComplex { r: v, i: 0.0 },
                    if v.is_finite() { v as u8 } else { 0 },
                    s,
                )
            }
            Some(RObject::Complex(vals)) => {
                let z = vals.get(idx).copied().unwrap_or(nan_complex);
                let s = if z.r.to_bits() == r_core::object::NA_REAL_BITS
                    || z.i.to_bits() == r_core::object::NA_REAL_BITS
                {
                    "\0NA".to_string()
                } else {
                    r_core::print::format_complex(z)
                };
                (0, z.r, z, 0, s)
            }
            Some(RObject::Raw(vals)) => {
                let v = vals.get(idx).copied().unwrap_or(0);
                (
                    v as i32,
                    v as f64,
                    r_core::object::RComplex {
                        r: v as f64,
                        i: 0.0,
                    },
                    v,
                    format!("{v:02x}"),
                )
            }
            _ => (0, f64::NAN, nan_complex, 0, String::new()),
        }
    };
    // Column-major positions: cbind column j is operand j recycled down the
    // rows; rbind row i is operand i with elements running across columns.
    let mut raws = Vec::with_capacity(total);
    let mut logicals = Vec::with_capacity(total);
    let mut ints = Vec::with_capacity(total);
    let mut reals = Vec::with_capacity(total);
    let mut complexes = Vec::with_capacity(total);
    let mut texts = Vec::with_capacity(if rank == 6 { total } else { 0 });
    let mut cell_refs: Vec<(ValueId, usize)> = Vec::with_capacity(total);
    for flat in 0..total {
        let row = flat % nrow;
        let col = flat / nrow;
        let (operand, element_row) = if op == CBIND {
            let (k, local_col) = col_map
                .get(col)
                .copied()
                .unwrap_or((col.min(operands.len().saturating_sub(1)), 0));
            let (rows_i, _) = shapes.get(k).copied().unwrap_or((1, 1));
            (operands[k], row + local_col * rows_i.max(1))
        } else {
            let (k, local_row) = row_map
                .get(row)
                .copied()
                .unwrap_or((row.min(operands.len().saturating_sub(1)), 0));
            let (rows_i, _) = shapes.get(k).copied().unwrap_or((1, 1));
            // within the operand the column-major flat index reads local
            // row plus the column stride exactly as the matrix layout
            // arranges; cell's modulo recycles vectors correctly
            (operands[k], local_row + col * rows_i.max(1))
        };
        if rank == 7 {
            cell_refs.push((operand, element_row));
            continue;
        }
        // As in GNU's xcopyStringWithRecycle, keep each original string
        // entry. Decoding a bytes-marked cell can lose both the encoding
        // and any octets that are not valid UTF-8.
        if rank == 6
            && let Some(RObject::String(values)) = heap.object(operand)
        {
            let index = element_row % values.len().max(1);
            texts.push(
                values
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| interner.intern_string("\0NA")),
            );
            continue;
        }
        let (iv, rv, zv, bv, tv) = cell(heap, operand, element_row);
        if rank == 6 {
            texts.push(interner.intern_string(&tv));
            continue;
        }
        ints.push(iv);
        reals.push(rv);
        complexes.push(zv);
        raws.push(bv);
        // GNU's raw-to-logical coercion answers nonzero as TRUE; logical
        // and integer sources already carry their exact NA/0/1 encoding in
        // the integer lane.
        logicals.push(if iv == r_core::object::NA_INTEGER {
            r_core::object::NA_INTEGER
        } else {
            i32::from(iv != 0)
        });
    }
    let matrix = if rank == 7 {
        // GNU's VECSXP bind lane: list operands contribute their cells
        // directly while atomic operands are first coerced to lists of
        // scalar cells. The extraction index is modulo the source length
        // exactly as xcopy*WithRecycle arranges.
        let mut items = Vec::with_capacity(total);
        for &(operand, element_row) in &cell_refs {
            let len = bind_operand_length(heap, operand).max(1);
            let idx = element_row % len;
            let item = match heap.object(operand) {
                Some(RObject::List(vals)) => vals.get(idx).copied().unwrap_or(ValueId::NIL),
                Some(RObject::Language { .. }) | Some(RObject::Pairlist { .. }) => {
                    bind_language_cell(heap, operand, idx).unwrap_or(ValueId::NIL)
                }
                Some(RObject::Logical(vals)) => {
                    let v = vals.get(idx).copied().unwrap_or(r_core::object::NA_INTEGER);
                    heap.alloc(RObject::Logical(vec![v]))
                }
                Some(RObject::Integer(vals)) => {
                    let v = vals.get(idx).copied().unwrap_or(r_core::object::NA_INTEGER);
                    heap.alloc(RObject::Integer(vec![v]))
                }
                Some(RObject::Real(vals)) => {
                    let v = vals
                        .get(idx)
                        .copied()
                        .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS));
                    heap.alloc(RObject::Real(vec![v]))
                }
                Some(RObject::Complex(vals)) => {
                    let v = vals.get(idx).copied().unwrap_or(r_core::object::RComplex {
                        r: f64::from_bits(r_core::object::NA_REAL_BITS),
                        i: f64::from_bits(r_core::object::NA_REAL_BITS),
                    });
                    heap.alloc(RObject::Complex(vec![v]))
                }
                Some(RObject::Raw(vals)) => {
                    let v = vals.get(idx).copied().unwrap_or(0);
                    heap.alloc(RObject::Raw(vec![v]))
                }
                Some(RObject::String(vals)) => {
                    let v = vals
                        .get(idx)
                        .copied()
                        .unwrap_or_else(|| interner.intern_string("\0NA"));
                    heap.alloc(RObject::String(vec![v]))
                }
                // GNU's fallback for non-vector objects repeats the object
                // itself in each list cell.
                _ => operand,
            };
            items.push(item);
        }
        heap.alloc(RObject::List(items))
    } else {
        match rank {
            6 => heap.alloc(RObject::String(texts)),
            5 => heap.alloc(RObject::Complex(complexes)),
            4 => heap.alloc(RObject::Real(reals)),
            3 => heap.alloc(RObject::Integer(ints)),
            2 => heap.alloc(RObject::Logical(logicals)),
            1 => heap.alloc(RObject::Raw(raws)),
            _ => heap.alloc(RObject::Logical(logicals)),
        }
    };
    let dim = heap.alloc(RObject::Integer(vec![nrow as i32, ncol as i32]));
    let matrix = copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from)?;
    // GNU treats only rank-two objects as matrices. A one-dimensional
    // table contributes its first dimnames component as vector names.
    // Keep the interned entries throughout so NA and "NA" stay distinct.
    let axis_names = |operand, axis: usize| {
        let id = get_attrib(heap, interner, operand, "dimnames")?;
        let RObject::List(entries) = heap.object(id)? else {
            return None;
        };
        entries.get(axis).copied()
    };
    let margin_extent = if op == CBIND { nrow } else { ncol };
    let margin_axis = usize::from(op != CBIND);
    let margin_names = operands.iter().enumerate().find_map(|(k, &operand)| {
        let value = if is_matrix_operand[k] {
            axis_names(operand, margin_axis)?
        } else if get_attrib(heap, interner, operand, "dim").is_some_and(
            |id| matches!(heap.object(id),Some(RObject::Integer(dims)) if dims.len()==1),
        ) {
            axis_names(operand, 0)?
        } else {
            get_attrib(heap, interner, operand, "names")?
        };
        matches!(heap.object(value),Some(RObject::String(entries)) if entries.len()==margin_extent)
            .then_some(value)
    });
    let bind_map = if op == CBIND { &col_map } else { &row_map };
    let bind_axes: Vec<_> = operands
        .iter()
        .map(|&operand| axis_names(operand, 1 - margin_axis))
        .collect();
    let empty = interner.intern_string("");
    let mut any_bind_names = false;
    let mut bind_names = Vec::with_capacity(bind_map.len());
    for &(k, m) in bind_map {
        let label = if is_matrix_operand[k] {
            bind_axes[k].and_then(|id| match heap.object(id) {
                Some(RObject::String(entries)) => entries.get(m).copied(),
                _ => None,
            })
        } else {
            tags.get(k)
                .and_then(Option::as_deref)
                .map(|s| interner.intern_string(s))
        };
        any_bind_names |= label.is_some();
        bind_names.push(label.unwrap_or(empty));
    }
    if common == 0 || any_bind_names || margin_names.is_some() {
        let tag_vec = if any_bind_names {
            heap.alloc(RObject::String(bind_names))
        } else {
            ValueId::NIL
        };
        let margin_vec = margin_names.unwrap_or(ValueId::NIL);
        // The untagged orientation carries NULL exactly as GNU — an empty
        // character vector would read non-null to is.null.
        let (first, second) = if op == CBIND {
            (margin_vec, tag_vec)
        } else {
            (tag_vec, margin_vec)
        };
        let dn = heap.alloc(RObject::List(vec![first, second]));
        copy_with_attrib(heap, interner, matrix, "dimnames", dn).map_err(RSignal::from)
    } else {
        Ok(matrix)
    }
}
