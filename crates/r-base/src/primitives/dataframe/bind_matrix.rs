use super::bind::{bind_language_cell, bind_operand_length};
use super::*;

use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};

/// One operand occupies a contiguous run of columns or a stripe of rows.
/// Select the conversion once per operand, including when recycling a vector.
struct BindBlock {
    by_column: bool,
    rows: usize,
    offset: usize,
    extent: usize,
}

impl BindBlock {
    fn write<S: Copy, T: Copy>(&self, out: &mut [T], src: &[S], mut convert: impl FnMut(S) -> T) {
        if out.is_empty() || self.extent == 0 || src.is_empty() {
            return;
        }
        if self.by_column {
            let start = self.offset * self.rows;
            let end = start + self.extent * self.rows;
            for chunk in out[start..end].chunks_mut(src.len()) {
                for (dest, &value) in chunk.iter_mut().zip(src) {
                    *dest = convert(value);
                }
            }
        } else if self.extent == 1 && src.len() == out.len() / self.rows {
            for (dest, &value) in out[self.offset..].iter_mut().step_by(self.rows).zip(src) {
                *dest = convert(value);
            }
        } else {
            let mut values = src.iter().cycle();
            for column in out.chunks_exact_mut(self.rows) {
                let stripe = &mut column[self.offset..self.offset + self.extent];
                for (dest, &value) in stripe.iter_mut().zip(&mut values) {
                    *dest = convert(value);
                }
            }
        }
    }

    fn fill(
        &self,
        out: &mut RObject,
        src: &RObject,
        interner: &mut SymbolInterner,
    ) -> Result<(), EvalError> {
        use RObject::{Complex, Integer, Logical, Raw, Real, String};
        let real = |x: i32| {
            if x == NA_INTEGER {
                f64::from_bits(NA_REAL_BITS)
            } else {
                f64::from(x)
            }
        };
        // GNU promotes even NA and NaN real parts with a zero imaginary part.
        let complex = |r| RComplex { r, i: 0.0 };
        match (out, src) {
            (Raw(d), Raw(s)) => self.write(d, s, |x| x),
            (Logical(d), Raw(s)) => self.write(d, s, |x| i32::from(x != 0)),
            (Integer(d), Raw(s)) => self.write(d, s, i32::from),
            (Logical(d) | Integer(d), Logical(s) | Integer(s)) => self.write(d, s, |x| x),
            (Real(d), Raw(s)) => self.write(d, s, f64::from),
            (Real(d), Logical(s) | Integer(s)) => self.write(d, s, real),
            (Real(d), Real(s)) => self.write(d, s, |x| x),
            (Complex(d), Raw(s)) => self.write(d, s, |x| complex(f64::from(x))),
            (Complex(d), Logical(s) | Integer(s)) => self.write(d, s, |x| complex(real(x))),
            (Complex(d), Real(s)) => self.write(d, s, complex),
            (Complex(d), Complex(s)) => self.write(d, s, |x| x),
            // Copy string handles directly to preserve encodings and arbitrary bytes.
            (String(d), String(s)) => self.write(d, s, |x| x),
            (String(d), Raw(s)) => {
                self.write(d, s, |x| interner.intern_string(&format!("{x:02x}")))
            }
            (String(d), Logical(s)) => self.write(d, s, |x| {
                interner.intern_string(match x {
                    NA_INTEGER => "\0NA",
                    0 => "FALSE",
                    _ => "TRUE",
                })
            }),
            (String(d), Integer(s)) => self.write(d, s, |x| {
                if x == NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&x.to_string())
                }
            }),
            (String(d), Real(s)) => self.write(d, s, |x| {
                if x.to_bits() == NA_REAL_BITS {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::print::format_real(x))
                }
            }),
            (String(d), Complex(s)) => self.write(d, s, |z| {
                if z.r.to_bits() == NA_REAL_BITS || z.i.to_bits() == NA_REAL_BITS {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::print::format_complex(z))
                }
            }),
            _ => return Err(EvalError::TypeError("invalid matrix operand")),
        }
        Ok(())
    }
}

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
    let cell_bytes = match rank {
        1 => size_of::<u8>(),
        2 | 3 => size_of::<i32>(),
        4 => size_of::<f64>(),
        5 => size_of::<RComplex>(),
        6 => size_of::<r_core::intern::InternedStr>(),
        // Include space for boxed scalar cells when promoting to a list.
        _ => size_of::<ValueId>() + size_of::<RObject>(),
    };
    heap.check_allocation(bound, axis_bytes)?;
    heap.check_allocation(total, cell_bytes)?;
    let limit = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);
    if bound > limit / axis_bytes || total > (limit - bound * axis_bytes) / cell_bytes {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    let by_column = op == CBIND;
    let mut bind_map = Vec::with_capacity(bound);
    for (k, &(r, c)) in shapes.iter().enumerate() {
        let extent = if by_column { c } else { r };
        bind_map.extend((0..extent).map(|m| (k, m)));
    }
    let roots = heap.eval.eval_roots.frame();
    let matrix = if rank == 7 {
        let mut items = Vec::with_capacity(total);
        for flat in 0..total {
            let row = flat % nrow;
            let col = flat / nrow;
            let (k, local) = bind_map[if by_column { col } else { row }];
            let operand = operands[k];
            let element_row = if by_column {
                row + local * shapes[k].0
            } else {
                local + col * shapes[k].0
            };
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
        let mut output = match rank {
            1 => RObject::Raw(vec![0; total]),
            3 => RObject::Integer(vec![0; total]),
            4 => RObject::Real(vec![0.0; total]),
            5 => RObject::Complex(vec![RComplex { r: 0.0, i: 0.0 }; total]),
            6 => RObject::String(vec![interner.intern_string(""); total]),
            _ => RObject::Logical(vec![0; total]),
        };
        let mut offset = 0;
        for (&operand, &(r, c)) in operands.iter().zip(&shapes) {
            heap.check_numerical_limits()?;
            let extent = if by_column { c } else { r };
            if total > 0
                && extent > 0
                && let Some(src) = heap.object(operand)
            {
                BindBlock {
                    by_column,
                    rows: nrow,
                    offset,
                    extent,
                }
                .fill(&mut output, src, interner)?;
            }
            offset += extent;
        }
        heap.alloc(output)
    };
    // The result is fresh. Copying it to add each attribute duplicates the
    // entire matrix, even when only the axis labels change.
    roots.protect(matrix);
    let dim = heap.alloc(RObject::Integer(vec![nrow as i32, ncol as i32]));
    arithmetic::install_attribute_in_place(heap, interner, matrix, "dim", dim);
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
    let bind_axes: Vec<_> = operands
        .iter()
        .map(|&operand| axis_names(operand, 1 - margin_axis))
        .collect();
    let empty = interner.intern_string("");
    let mut any_bind_names = false;
    let mut bind_names = Vec::with_capacity(bind_map.len());
    for &(k, m) in &bind_map {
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
        arithmetic::install_attribute_in_place(heap, interner, matrix, "dimnames", dn);
    }
    Ok(matrix)
}
