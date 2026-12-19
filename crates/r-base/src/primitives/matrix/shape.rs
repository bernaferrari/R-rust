//! Matrix shape inspection, conversion, transpose, index matrices, and margin extraction.

use super::super::*;

/// row/col — the index matrices: row(x)[i,j] = i, col(x)[i,j] = j over the
/// input's dimensions. GNU allocates a fresh index matrix with only the dim
/// attribute; input dimnames deliberately do not ride across.
pub fn rowcol_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    let x = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("row/col require x"))?;
    let as_factor = positional.get(1).is_some_and(|v| logical_scalar(heap, *v));
    let dims: Vec<i32> = get_attrib(heap, interner, x, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .ok_or_else(|| {
            let which = if op == ROW_FN { "row" } else { "col" };
            // GNU's exact sprintf-attributed text — the invoking
            // primitive's name completing the message exactly as
            // do_rowscols arranges.
            EvalError::Condition(format!(
                "a matrix-like object is required as argument to '{which}'"
            ))
        })
        .map_err(RSignal::from)?;
    let nrow = dims[0] as usize;
    let ncol = if dims.len() > 1 { dims[1] as usize } else { 1 };
    let mut out = Vec::with_capacity(nrow * ncol);
    for c in 0..ncol {
        for r in 0..nrow {
            out.push(if op == ROW_FN {
                r as i32 + 1
            } else {
                c as i32 + 1
            });
        }
    }
    let result = heap.alloc(RObject::Integer(out));
    let result = if as_factor {
        // GNU row/col(as.factor=TRUE) factor exactly: codes are the row or
        // column indices and the complete 1:dimension sequence supplies the
        // levels, with dim still attached after the factor attributes.
        let extent = if op == ROW_FN { nrow } else { ncol };
        let level_ids: Vec<_> = (1..=extent)
            .map(|level| interner.intern_string(&level.to_string()))
            .collect();
        let levels_obj = heap.alloc(RObject::String(level_ids));
        let factored = copy_with_attrib(heap, interner, result, "levels", levels_obj)
            .map_err(RSignal::from)?;
        let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
        copy_with_attrib(heap, interner, factored, "class", class_obj).map_err(RSignal::from)?
    } else {
        result
    };
    let dims_obj = heap.alloc(RObject::Integer(dims));
    copy_with_attrib(heap, interner, result, "dim", dims_obj).map_err(RSignal::from)
}

/// t(x) — GNU's transpose exactly: dims swap and the column-major
/// data reorders as out[j,m+i*n]... expressed index-exactly: element
/// (i,j) of the input lands at (j,i), so out[k] where k = i + j*nrow
/// maps from in[j + i*ncol_out]... the column-major permutation.
pub fn transpose_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x"])?;
    let Some(x) = slots[0] else {
        return Ok(ValueId::NIL);
    };
    // as.matrix coercion exactly as GNU: vectors become single-column.
    let (data_len, nrow, ncol) = matrix_shape(heap, interner, x);
    if nrow == 0 || ncol == 0 {
        return Ok(x);
    }
    let object = match heap.object(x) {
        Some(obj) => obj.clone(),
        None => return Ok(ValueId::NIL),
    };
    let permute = |idx_of: usize| -> usize {
        let i = idx_of % ncol;
        let j = idx_of / ncol;
        j + i * nrow
    };
    let result = match object {
        RObject::Real(values) => {
            let perm: Vec<f64> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Real(perm))
        }
        RObject::Integer(values) => {
            let perm: Vec<i32> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Integer(perm))
        }
        RObject::Logical(values) => {
            let perm: Vec<i32> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Logical(perm))
        }
        RObject::String(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::String(perm))
        }
        RObject::List(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::List(perm))
        }
        RObject::Complex(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Complex(perm))
        }
        _ => return Ok(x),
    };
    let _ = data_len;
    // dim becomes c(ncol, nrow) exactly, the dimnames swapping margins
    // exactly as GNU's do_transpose — the row names answering first.
    let dim_id = heap.alloc(RObject::Integer(vec![ncol as i32, nrow as i32]));
    let result = copy_with_attrib(heap, interner, result, "dim", dim_id)?;
    let dimnames = get_attrib(heap, interner, x, "dimnames");
    if let Some(dn) = dimnames
        && let Some(RObject::List(items)) = heap.object(dn).cloned()
    {
        if items.len() == 2 {
            let first = items[0];
            let second = items[1];
            let mut swapped = heap.alloc(RObject::List(vec![second, first]));
            // GNU do_transpose swaps names(dimnames) alongside the two margins.
            if let Some(dn_names_id) = get_attrib(heap, interner, dn, "names")
                && let Some(RObject::String(ns)) = heap.object(dn_names_id).cloned()
                && ns.len() == 2
            {
                let swapped_names = heap.alloc(RObject::String(vec![ns[1], ns[0]]));
                swapped = copy_with_attrib(heap, interner, swapped, "names", swapped_names)
                    .map_err(RSignal::from)?;
            }
            return copy_with_attrib(heap, interner, result, "dimnames", swapped)
                .map_err(RSignal::from);
        }
        if items.len() == 1 {
            // GNU do_transpose on a 1-D array turns dimnames = list(a) into
            // list(NULL, a) with names = c("", name_a) when named.
            let mut swapped = heap.alloc(RObject::List(vec![ValueId::NIL, items[0]]));
            if let Some(dn_names_id) = get_attrib(heap, interner, dn, "names")
                && let Some(RObject::String(ns)) = heap.object(dn_names_id).cloned()
                && !ns.is_empty()
            {
                let empty = interner.intern_string("");
                let swapped_names = heap.alloc(RObject::String(vec![empty, ns[0]]));
                swapped = copy_with_attrib(heap, interner, swapped, "names", swapped_names)
                    .map_err(RSignal::from)?;
            }
            return copy_with_attrib(heap, interner, result, "dimnames", swapped)
                .map_err(RSignal::from);
        }
    }
    Ok(result)
}

/// The shape helper transpose and as.matrix share: (len, nrow, ncol)
/// with vectors reading as single-column exactly as as.matrix.
pub fn matrix_shape(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: r_core::id::ValueId,
) -> (usize, usize, usize) {
    let len = vector_length(heap, x).unwrap_or(0);
    match get_attrib(heap, interner, x, "dim") {
        Some(dim_id) => {
            let dims: Vec<usize> = match heap.object(dim_id) {
                Some(RObject::Integer(values)) => {
                    values.iter().map(|v| (*v).max(0) as usize).collect()
                }
                _ => Vec::new(),
            };
            if dims.len() == 2 {
                (len, dims[0], dims[1])
            } else {
                (len, len, 1)
            }
        }
        None => (len, len, 1),
    }
}

/// is.matrix(x) — exactly GNU: a two-dimensional dim attribute.
pub fn is_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "is.matrix", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let slots = eval_matched_args(heap, interner, probe.promised_args, caller_env, &["x"])?;
    let answer = slots[0].is_some_and(|x| match get_attrib(heap, interner, x, "dim") {
        Some(dim_id) => match heap.object(dim_id) {
            Some(RObject::Integer(values)) => values.len() == 2,
            _ => false,
        },
        None => false,
    });
    Ok(heap.alloc(RObject::Logical(vec![i32::from(answer)])))
}

/// as.matrix(x) — vectors gain the single-column dim exactly as GNU;
/// matrices pass through unchanged.
pub fn as_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x"])?;
    let Some(x) = slots[0] else {
        return Ok(ValueId::NIL);
    };
    if let Some(dim_id) = get_attrib(heap, interner, x, "dim")
        && let Some(RObject::Integer(values)) = heap.object(dim_id)
        && values.len() == 2
    {
        return Ok(x);
    }
    // For `dist` objects (matching as.matrix.dist), expand the lower-triangle
    // vector symmetrically into a Size x Size column-major matrix.
    if class_contains(heap, interner, x, "dist")
        && let Some(size_id) = get_attrib(heap, interner, x, "Size")
    {
        let n = match heap.object(size_id) {
            Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as usize,
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(0) as usize
            }
            _ => 0,
        };
        if n > 0 {
            let elems = reals_of_value(heap, x).unwrap_or_default();
            let mut cells = vec![0.0f64; n * n];
            let mut idx = 0usize;
            for j in 0..n.saturating_sub(1) {
                for i in (j + 1)..n {
                    let v = elems.get(idx).copied().unwrap_or(0.0);
                    cells[j * n + i] = v;
                    cells[i * n + j] = v;
                    idx += 1;
                }
            }
            let mat = heap.alloc(RObject::Real(cells));
            let dim = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
            return copy_with_attrib(heap, interner, mat, "dim", dim).map_err(RSignal::from);
        }
    }
    // For data frames (matching as.matrix.data.frame), coerce equal-length
    // columns to a common type in column-major order with row/col names.
    if let Some(RObject::List(columns)) = heap.object(x).cloned() {
        let ncols = columns.len();
        // GNU's zero-column arrangement exactly — an empty frame coerces
        // to a logical matrix of zero columns and the frame's row count
        // exactly as as.matrix.data.frame arranges.
        if ncols == 0 && class_contains(heap, interner, x, "data.frame") {
            let nrows = match get_attrib(heap, interner, x, "row.names") {
                Some(rn) => vector_length(heap, rn).unwrap_or(0),
                None => 0,
            };
            let mat = heap.alloc(RObject::Logical(Vec::new()));
            let dim_id = heap.alloc(RObject::Integer(vec![nrows as i32, 0]));
            let out =
                copy_with_attrib(heap, interner, mat, "dim", dim_id).map_err(RSignal::from)?;
            let row_names = get_attrib(heap, interner, x, "row.names");
            let dn = heap.alloc(RObject::List(vec![
                row_names.unwrap_or(ValueId::NIL),
                ValueId::NIL,
            ]));
            return copy_with_attrib(heap, interner, out, "dimnames", dn).map_err(RSignal::from);
        }
        if ncols > 0 {
            let col_values: Vec<Vec<f64>> = columns
                .iter()
                .map(|c| match heap.object(*c) {
                    Some(RObject::Real(v)) => Some(v.clone()),
                    Some(RObject::Integer(v)) => Some(v.iter().map(|&e| e as f64).collect()),
                    Some(RObject::Logical(v)) => Some(
                        v.iter()
                            .map(|&e| {
                                if e == 0 {
                                    0.0
                                } else if e == i32::MIN {
                                    f64::from_bits(r_core::object::NA_REAL_BITS)
                                } else {
                                    1.0
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            if col_values.len() == ncols {
                let nrows = col_values[0].len();
                if col_values.iter().all(|c| c.len() == nrows) {
                    let mut flat = Vec::with_capacity(nrows * ncols);
                    for c in &col_values {
                        flat.extend_from_slice(c);
                    }
                    let mat = heap.alloc(RObject::Real(flat));
                    let dim_id = heap.alloc(RObject::Integer(vec![nrows as i32, ncols as i32]));
                    let out = copy_with_attrib(heap, interner, mat, "dim", dim_id)
                        .map_err(RSignal::from)?;
                    // the dimnames exactly as the frame's row.names and
                    // column names arrange
                    let row_names = get_attrib(heap, interner, x, "row.names");
                    let col_names = get_attrib(heap, interner, x, "names");
                    if let Some(cn) = col_names {
                        let dn =
                            heap.alloc(RObject::List(vec![row_names.unwrap_or(ValueId::NIL), cn]));
                        let out2 = copy_with_attrib(heap, interner, out, "dimnames", dn)
                            .map_err(RSignal::from)?;
                        return Ok(out2);
                    }
                    return Ok(out);
                }
            }
        }
    }
    let len = vector_length(heap, x).unwrap_or(0) as i32;
    let dim_id = heap.alloc(RObject::Integer(vec![len, 1]));
    copy_with_attrib(heap, interner, x, "dim", dim_id).map_err(RSignal::from)
}

/// Extract one margin slice from a column-major matrix exactly as GNU's
/// apply indexing — margin 1 row idx strides by nrow, margin 2 column
/// idx is contiguous.
pub fn extract_matrix_margin(
    heap: &mut Heap,
    interner: &SymbolInterner,
    matrix: ValueId,
    margin: usize,
    idx: usize,
    nrow: usize,
    ncol: usize,
) -> EvalResult {
    let _ = interner;
    macro_rules! slice_of {
        ($v:expr, $ty:ty) => {{
            let indices: Vec<usize> = if margin == 1 {
                (0..ncol).map(|c| c * nrow + idx).collect()
            } else {
                (0..nrow).map(|r| idx * nrow + r).collect()
            };
            let out: Vec<$ty> = indices.iter().filter_map(|i| $v.get(*i).copied()).collect();
            out
        }};
    }
    match heap.object(matrix) {
        Some(RObject::Integer(v)) => {
            let out = slice_of!(v, i32);
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(RObject::Real(v)) => {
            let out = slice_of!(v, f64);
            Ok(heap.alloc(RObject::Real(out)))
        }
        Some(RObject::Logical(v)) => {
            let out = slice_of!(v, i32);
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(RObject::String(v)) => {
            let out = slice_of!(v, r_core::intern::InternedStr);
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::Complex(v)) => {
            let out = slice_of!(v, r_core::object::RComplex);
            Ok(heap.alloc(RObject::Complex(out)))
        }
        _ => Err(EvalError::TypeError("apply requires a vector").into()),
    }
}
