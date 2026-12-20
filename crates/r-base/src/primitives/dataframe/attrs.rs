use super::*;

/// Apply a logical mask or increasing integer row indices once across
/// all columns of an ordinary data frame. Leave
/// recycling, missing rows, explicit labels, subclasses and column methods
/// to [.data.frame. This path is only for calls that keep the frame shape.
pub(in crate::primitives) fn filter_rows(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let (frame, mask) = (values[0], values[1]);
    let Some(RObject::List(cols)) = heap.object(frame) else {
        return Ok(ValueId::NIL);
    };
    let attr = |name| get_attrib(heap, interner, frame, name);
    let (Some(class), Some(names), Some(rows)) = (attr("class"), attr("names"), attr("row.names"))
    else {
        return Ok(ValueId::NIL);
    };
    let Some(RObject::Integer(row_names)) = heap.object(rows) else {
        return Ok(ValueId::NIL);
    };
    let &[r_core::object::NA_INTEGER, count] = row_names.as_slice() else {
        return Ok(ValueId::NIL);
    };
    if count >= 0 || count == i32::MIN {
        return Ok(ValueId::NIL);
    }
    let n = (-count) as usize;
    let mut has_factor = false;
    if cols.is_empty()
        || heap.get(frame).is_some_and(|s| s.flags.s4)
        || heap
            .get(mask)
            .is_some_and(|s| s.attrib != ValueId::NIL || s.flags.s4)
        || !matches!(heap.object(class),Some(RObject::String(v)) if v.len()==1 && interner.string_text(v[0])=="data.frame")
        || !matches!(heap.object(names), Some(RObject::String(v)) if v.len()==cols.len())
        || !r_core::attrib::has_attribute_count(heap, frame, 3)
        || !cols.iter().all(|&id| {
            heap.get(id).is_some_and(|s| {
                !s.flags.s4
                    && (s.attrib == ValueId::NIL || {
                        has_factor = true;
                        model::factor_levels(heap, interner, id).is_some()
                    })
                    && matches!(
                        s.body,
                        RObject::Logical(_)
                            | RObject::Integer(_)
                            | RObject::Real(_)
                            | RObject::String(_)
                            | RObject::Raw(_)
                            | RObject::Complex(_)
                            | RObject::Altrep(_)
                    )
                    && vector_length(heap, id) == Some(n)
            })
        })
    {
        return Ok(ValueId::NIL);
    }
    // Strictly increasing positive indices preserve unique integer row
    // labels. Duplicates, negatives and missing rows need R's name repair.
    let kept = match heap.object(mask) {
        Some(RObject::Logical(flags)) if flags.len() == n => {
            let mut kept = 0;
            for (i, &flag) in flags.iter().enumerate() {
                if i.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                match flag {
                    1 => kept += 1,
                    0 => (),
                    _ => return Ok(ValueId::NIL),
                }
            }
            kept
        }
        Some(RObject::Integer(indices)) if indices.len() <= n => {
            let mut prev = 0;
            for (i, &v) in indices.iter().enumerate() {
                if i.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                if v <= prev || v as usize > n {
                    return Ok(ValueId::NIL);
                }
                prev = v;
            }
            indices.len()
        }
        Some(RObject::Altrep(provider))
            if provider.compact_integer_sequence().is_some_and(|seq| {
                seq.increment() == 1
                    && seq
                        .bounds()
                        .is_some_and(|(lo, hi)| lo > 0 && hi as usize <= n)
            }) =>
        {
            provider.len()
        }
        _ => return Ok(ValueId::NIL),
    };
    let columns = cols.clone();
    // Only plain factors with the original [ method can be sliced by
    // selecting codes and reattaching their levels and class.
    if has_factor {
        let sym = interner.intern_symbol("[.factor");
        let Some((method, _)) = dispatch::resolve_s3_method(heap, interner, caller_env, sym)?
        else {
            return Ok(ValueId::NIL);
        };
        let Some(RObject::Closure { formals, body, env }) = heap.object(method) else {
            return Ok(ValueId::NIL);
        };
        if heap.packages.default_methods.get(&sym) != Some(&[method, *formals, *body, *env])
            || heap.eval.debugged.contains(&method)
        {
            return Ok(ValueId::NIL);
        }
    }
    let workspace = heap.reserve_workspace(kept.saturating_mul(size_of::<usize>()))?;
    let mut positions = Vec::with_capacity(kept);
    match heap.object(mask) {
        Some(RObject::Logical(flags)) => positions.extend(
            flags
                .iter()
                .enumerate()
                .filter_map(|(i, &keep)| (keep == 1).then_some(i)),
        ),
        Some(RObject::Integer(indices)) => {
            positions.extend(indices.iter().map(|&i| i as usize - 1))
        }
        Some(RObject::Altrep(provider)) => {
            let Some(seq) = provider.compact_integer_sequence() else {
                return Ok(ValueId::NIL);
            };
            let start = seq.first() as usize - 1;
            positions.extend(start..start + kept);
        }
        _ => return Ok(ValueId::NIL),
    }
    let mut filtered = Vec::with_capacity(columns.len());
    for col in columns {
        heap.check_numerical_limits()?;
        heap.check_allocation(
            kept,
            match heap.object(col) {
                Some(RObject::Raw(_)) => 1,
                Some(RObject::Integer(_) | RObject::Logical(_)) => 4,
                Some(RObject::Complex(_)) => 16,
                _ => 8,
            },
        )?;
        let selected = roots.protect(extract_elements(heap, interner, col, &positions)?);
        if has_factor && heap.get(col).is_some_and(|s| s.attrib != ValueId::NIL) {
            copy_shallow_attributes(heap, col, selected);
        }
        filtered.push(selected);
    }
    // As in attr(x, "row.names") <- rows, compact explicit 1:k labels
    // only for k > 2. Increasing positions make the last item sufficient.
    heap.check_allocation(kept, size_of::<i32>())?;
    let labels = if kept > 2 && positions[kept - 1] == kept - 1 {
        vec![r_core::object::NA_INTEGER, kept as i32]
    } else {
        positions.iter().map(|&i| i as i32 + 1).collect()
    };
    drop(positions);
    drop(workspace);
    let rows = roots.protect(heap.alloc(RObject::Integer(labels)));
    let out = roots.protect(heap.alloc(RObject::List(filtered)));
    for (key, value) in [("names", names), ("row.names", rows), ("class", class)] {
        arithmetic::install_attribute_in_place(heap, interner, out, key, value);
    }
    Ok(out)
}

/// Unlike attr<-, copyDFattr mutates its output. Clone the pairlist spine
/// but share its values, preserving compact row names and reference objects.
pub(in crate::primitives) fn copy_df_attr(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let actuals = raw_args(heap, args);
    let mut operands = Vec::with_capacity(actuals.len());
    for expr in actuals {
        let value = eval(heap, interner, expr, caller_env)?;
        operands.push(roots.protect(force_if_promise(heap, interner, value)?));
    }
    let &[source, dest] = operands.as_slice() else {
        let n = operands.len();
        let suffix = if n == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{n} argument{suffix} passed to .Internal(copyDFattr) which requires 2"
        ))
        .into());
    };
    let (mut cursor, s4) = heap
        .get(source)
        .map_or((ValueId::NIL, false), |slot| (slot.attrib, slot.flags.s4));
    let mut entries = Vec::new();
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if entries.len() == heap.live_object_count() {
            return Err(EvalError::TypeError("cyclic attribute list").into());
        }
        entries.push((car, tag));
        cursor = cdr;
    }
    let mut attrib = ValueId::NIL;
    for (car, tag) in entries.into_iter().rev() {
        attrib = roots.protect(heap.alloc(RObject::Pairlist {
            car,
            cdr: attrib,
            tag,
        }));
    }
    if let Some(slot) = heap.get_mut(dest) {
        // is.object derives the OBJECT bit from the class attribute.
        slot.attrib = attrib;
        slot.flags.s4 = s4;
    }
    Ok(dest)
}

/// GNU's `$<-.data.frame` row-count discipline exactly — exact lengths
/// ride unchanged, divisor lengths recycle through the shared extraction,
/// everything else rejecting with GNU's row-count error.
pub(in crate::primitives) fn prepare_df_column(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    nr: usize,
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        return Ok(ValueId::NIL);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let classed = get_attrib(heap, interner, value, "class").is_some();
    let dim_attr = get_attrib(heap, interner, value, "dim");
    let is_frame = data_frame_shape(heap, interner, value).is_some();
    let ndim = if is_frame {
        2
    } else {
        dim_attr.and_then(|d| vector_length(heap, d)).unwrap_or(0)
    };
    let n = if ndim >= 1 {
        if is_frame {
            data_frame_shape(heap, interner, value)
                .map(|(vnr, _)| vnr)
                .unwrap_or(0)
        } else {
            dim_attr
                .and_then(|d| match heap.object(d) {
                    Some(RObject::Integer(v)) if !v.is_empty() => Some(v[0].max(0) as usize),
                    Some(RObject::Real(v)) if !v.is_empty() => Some(v[0].max(0.0) as usize),
                    _ => None,
                })
                .unwrap_or_else(|| vector_length(heap, value).unwrap_or(0))
        }
    } else if classed
        && let Some(length) = try_method_dispatch_evaluated(
            heap,
            interner,
            "length",
            ValueId::NIL,
            &[value],
            caller_env,
        )?
    {
        // Classed lists can store one component per field, not per row.
        match heap.object(length) {
            Some(RObject::Integer(v)) if v.len() == 1 && v[0] >= 0 => v[0] as usize,
            Some(RObject::Real(v)) if v.len() == 1 && v[0].is_finite() && v[0] >= 0.0 => {
                v[0] as usize
            }
            _ => return Err(EvalError::TypeError("invalid length").into()),
        }
    } else {
        vector_length(heap, value).unwrap_or(0)
    };
    if n > nr || (n < nr && (n == 0 || !nr.is_multiple_of(n) || ndim > 1)) {
        let rows = if n == 1 { "row" } else { "rows" };
        return Err(
            EvalError::Condition(format!("replacement has {n} {rows}, data has {nr}")).into(),
        );
    }
    let recycled = if n < nr && classed {
        let size = roots.protect(heap.alloc(RObject::Integer(
            vec![nr.try_into().map_err(|_| EvalError::TypeError("invalid length"))?],
        )));
        let tag = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("length.out"),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let tail = heap.alloc(RObject::Pairlist {
            car: size,
            cdr: ValueId::NIL,
            tag,
        });
        let args = roots.protect(heap.alloc(RObject::Pairlist {
            car: value,
            cdr: tail,
            tag: ValueId::NIL,
        }));
        try_method_dispatch_evaluated(heap, interner, "rep", args, &[value, size], caller_env)?
    } else {
        None
    };
    let mut result = value;
    if let Some(column) = recycled {
        result = roots.protect(column);
    } else if n < nr {
        // GNU's divisor recycling exactly — the positions cycling modulo
        // the replacement length through the shared extraction path.
        let positions: Vec<f64> = (0..nr).map(|i| (i % n + 1) as f64).collect();
        let index = heap.alloc(RObject::Real(positions));
        result = subset_impl(heap, interner, value, index)?;
        // Classed payloads keep their class metadata exactly as the public
        // extraction arranges — factor levels and class surviving recycling.
        if get_attrib(heap, interner, value, "class").is_some() {
            for key in ["levels", "class"] {
                if let Some(av) = get_attrib(heap, interner, value, key)
                    && get_attrib(heap, interner, result, key).is_none()
                {
                    result =
                        copy_with_attrib(heap, interner, result, key, av).map_err(RSignal::from)?;
                }
            }
        }
    }
    // GNU drops the names of atomic columns exactly as the column
    // arrangement arranges — at every length, exact or recycled, while
    // list columns keep theirs.
    if !matches!(heap.object(result), Some(RObject::List(_)))
        && get_attrib(heap, interner, result, "names").is_some()
    {
        result = copy_with_attrib(heap, interner, result, "names", ValueId::NIL)
            .map_err(RSignal::from)?;
    }
    Ok(result)
}

/// `data.matrix` — GNU's frame coercion exactly: every column becomes
/// numeric storage, factors reading their integer codes, logicals their
/// one-zero values, and the assembly carries the frame dimensions.
pub fn datamatrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let frame = operands[0];
    let (nrow, ncol) = data_frame_shape(heap, interner, frame).unwrap_or((0, 0));
    let columns: Vec<ValueId> = match heap.object(frame) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let mut vals: Vec<f64> = Vec::with_capacity(nrow * ncol);
    for col in columns.iter().take(ncol) {
        let rs = reals_of_value(heap, *col).unwrap_or_default();
        for i in 0..nrow {
            vals.push(
                rs.get(i)
                    .copied()
                    .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS)),
            );
        }
    }
    let matrix = heap.alloc(RObject::Real(vals));
    let dim = heap.alloc(RObject::Integer(vec![nrow as i32, ncol as i32]));
    copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from)
}

// GNU stats/src/complete_cases.c first determines a common case count,
// then scans values. A non-vector fails during the first pass, but an
// unsupported vector (e.g. raw) fails only after every length agrees.
#[derive(Default)]
struct CaseExtent {
    rows: Option<usize>,
    scan_error: Option<EvalError>,
}

impl CaseExtent {
    const MISMATCH: EvalError = EvalError::TypeError("not all arguments have the same length");

    fn include(&mut self, n: usize) -> Result<(), EvalError> {
        if self.rows.is_some_and(|len| len != n) {
            return Err(Self::MISMATCH);
        }
        self.rows = Some(n);
        Ok(())
    }

    fn empty_list(
        &mut self,
        heap: &Heap,
        interner: &SymbolInterner,
        id: ValueId,
    ) -> Result<(), EvalError> {
        // A bare list() contributes no count. A zero-column data frame
        // still has row names, possibly stored as c(NA_integer_, -n).
        let Some(rn) = get_attrib(heap, interner, id, "row.names") else {
            return Ok(());
        };
        let compact = match heap.object(rn) {
            Some(RObject::Integer(v)) if v.len() == 2 && v[0] == r_core::object::NA_INTEGER => {
                Some(v[1].unsigned_abs() as usize)
            }
            _ => None,
        };
        let n = compact.unwrap_or_else(|| vector_length(heap, rn).unwrap_or(0));
        if self.rows.is_none() || n == 0 {
            return self.include(n);
        }
        // In the second-operand case GNU's compcases compares against
        // INTEGER(u)[0] of the expanded names, not their length.
        let first = if compact.is_some() {
            Some(1)
        } else {
            heap.object(rn)
                .and_then(|obj| r_core::altrep::int_elt(obj, 0))
        };
        let first = first
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(Self::MISMATCH)?;
        self.include(first)
    }

    fn column(
        &mut self,
        heap: &Heap,
        interner: &SymbolInterner,
        id: ValueId,
        list_member: bool,
    ) -> Result<(), EvalError> {
        let invalid =
            |kind: &str| EvalError::Condition(format!("invalid 'type' ({kind}) of argument"));
        let Some(len) = heap.object(id).and_then(r_core::altrep::vector_len) else {
            return Err(invalid(if list_member {
                "unknown"
            } else {
                r_core::prim::type_name(heap, id)
            }));
        };
        let rows = match get_attrib(heap, interner, id, "dim").and_then(|dim| heap.object(dim)) {
            Some(RObject::Integer(dims)) if dims.len() == 2 => dims[0].max(0) as usize,
            _ => len,
        };
        self.include(rows)?;
        if len != 0
            && !matches!(
                heap.object(id),
                Some(
                    RObject::Integer(_)
                        | RObject::Logical(_)
                        | RObject::Real(_)
                        | RObject::Complex(_)
                        | RObject::String(_)
                        | RObject::Altrep(_)
                )
            )
        {
            self.scan_error
                .get_or_insert_with(|| invalid(r_core::prim::type_name(heap, id)));
        }
        Ok(())
    }
}

pub(in crate::primitives) fn complete_cases_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let arity = raw_args(heap, args).len();
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, arity, &roots)?;
    let mut extent = CaseExtent::default();
    for &id in &operands {
        if id == ValueId::NIL {
            continue;
        }
        match heap.object(id) {
            Some(RObject::List(cols)) if cols.is_empty() => {
                extent.empty_list(heap, interner, id)?
            }
            Some(RObject::List(cols)) => {
                for (i, &col) in cols.iter().enumerate() {
                    if i.is_multiple_of(4096) {
                        heap.check_numerical_limits()?;
                    }
                    extent.column(heap, interner, col, true)?;
                }
            }
            Some(RObject::Pairlist { .. }) => {
                let mut tail = id;
                for i in 0..heap.live_count() {
                    if i.is_multiple_of(4096) {
                        heap.check_numerical_limits()?;
                    }
                    let Some((car, cdr, _)) = pairlist_parts(heap, tail) else {
                        break;
                    };
                    extent.column(heap, interner, car, false)?;
                    tail = cdr;
                    if tail == ValueId::NIL {
                        break;
                    }
                }
                if tail != ValueId::NIL {
                    return Err(EvalError::TypeError("invalid pairlist").into());
                }
                // The pinned GNU second pass also requests LENGTH on the
                // pairlist itself, which is not a vector.
                extent.scan_error.get_or_insert(EvalError::TypeError(
                    "long vectors not supported yet: complete_cases.c:188",
                ));
            }
            _ => extent.column(heap, interner, id, false)?,
        }
    }
    let rows = extent.rows.ok_or(EvalError::TypeError(
        "no input has determined the number of cases",
    ))?;
    if let Some(error) = extent.scan_error {
        return Err(error.into());
    }
    heap.check_allocation(rows, size_of::<i32>())?;
    heap.check_numerical_limits()?;
    let mut out = Vec::new();
    out.try_reserve_exact(rows)
        .map_err(|_| EvalError::TypeError("memory limit exceeded"))?;
    out.resize(rows, 1i32);
    if rows != 0 {
        // Traverse each stored element exactly once. Matrix columns are
        // contiguous, including matrices nested inside a list/data frame.
        for id in operands {
            let cols = match heap.object(id) {
                Some(RObject::List(cols)) => cols.as_slice(),
                _ if id == ValueId::NIL => continue,
                _ => std::slice::from_ref(&id),
            };
            for &col in cols {
                let Some(obj) = heap.object(col) else {
                    continue;
                };
                let len = r_core::altrep::vector_len(obj).unwrap_or_default();
                for i in 0..len {
                    if i.is_multiple_of(16384) {
                        heap.check_numerical_limits()?;
                    }
                    let missing = if matches!(obj, RObject::Altrep(_)) {
                        r_core::altrep::real_elt(obj, i)
                            .map(f64::is_nan)
                            .or_else(|| {
                                r_core::altrep::int_elt(obj, i)
                                    .map(|x| x == r_core::object::NA_INTEGER)
                            })
                            .ok_or(EvalError::TypeError("invalid ALTREP representation"))?
                    } else {
                        element_is_na(heap, interner, col, i)
                    };
                    if missing {
                        out[i % rows] = 0;
                    }
                }
            }
        }
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(in crate::primitives) fn format_df_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Zero-length atomic input passes through unchanged exactly
    // as GNU's empty-frame formatting — the columns loop never
    // coerces what never appears.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let empty_atomic = match heap.object(operands[0]) {
        Some(RObject::String(v)) => v.is_empty(),
        Some(RObject::Real(v)) => v.is_empty(),
        Some(RObject::Integer(v)) => v.is_empty(),
        Some(RObject::Logical(v)) => v.is_empty(),
        _ => false,
    };
    if empty_atomic {
        return Ok(operands[0]);
    }
    Ok(operands[0])
}

pub(in crate::primitives) fn row_names_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // row.names() answers character labels even though automatic
    // data.frame row names are integer-valued underneath. GNU's
    // compact c(NA, -n) encoding expands here exactly as the
    // user-visible accessor arranges.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(existing) = get_attrib(heap, interner, operands[0], "row.names") {
        match heap.object(existing) {
            Some(RObject::String(_)) => return Ok(existing),
            Some(RObject::Integer(values)) => {
                let compact_n = if values.len() == 2 && values[0] == r_core::object::NA_INTEGER {
                    Some(values[1].unsigned_abs() as usize)
                } else {
                    None
                };
                let labels: Vec<r_core::intern::InternedStr> = if let Some(n) = compact_n {
                    (1..=n)
                        .map(|i| interner.intern_string(&i.to_string()))
                        .collect()
                } else {
                    values
                        .iter()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                interner.intern_string("\0NA")
                            } else {
                                interner.intern_string(&v.to_string())
                            }
                        })
                        .collect()
                };
                return Ok(heap.alloc(RObject::String(labels)));
            }
            _ => return Ok(existing),
        }
    }
    let n = match heap.object(operands[0]) {
        Some(RObject::List(items)) if !items.is_empty() => {
            vector_length(heap, items[0]).unwrap_or(0)
        }
        _ => vector_length(heap, operands[0]).unwrap_or(0),
    };
    let rows: Vec<r_core::intern::InternedStr> = (1..=n)
        .map(|i| interner.intern_string(&i.to_string()))
        .collect();
    Ok(heap.alloc(RObject::String(rows)))
}

pub(in crate::primitives) fn row_names_set_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Replacement form through the general desugar: row.names<-(x, value).
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    set_row_names(heap, interner, operands[0], operands[1], caller_env)
}

pub(in crate::primitives) fn set_row_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    labels: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let is_frame = data_frame_shape(heap, interner, object).is_some();
    // GNU's automatic-reset exactly — a NULL value on a data frame
    // restores the compact automatic row names c(NA, -n) rather
    // than stripping the attribute, exactly as row.names<-.data.frame
    // arranges: rownames() then answers the integer sequence.
    if (labels == ValueId::NIL || matches!(heap.object(labels), Some(RObject::Nil)))
        && let Some((nrow, _)) = data_frame_shape(heap, interner, object)
    {
        let compact = heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER,
            -(nrow as i32),
        ]));
        return copy_with_attrib(heap, interner, object, "row.names", compact)
            .map_err(RSignal::from);
    }
    // GNU's .rowNamesDF<- coercion exactly: on a data frame anything that
    // is an object or not an integer becomes character, so a double
    // sequence never lands in the row.names attribute (where the
    // zero-column subset path would then fail to read it back).
    let value = if is_frame {
        match heap.object(labels) {
            Some(RObject::String(_)) | Some(RObject::Nil) => labels,
            Some(RObject::Integer(_)) if get_attrib(heap, interner, labels, "class").is_none() => {
                labels
            }
            _ => coercion::coerce_character(heap, interner, labels)?,
        }
    } else {
        labels
    };
    if let Some((nrow, _)) = data_frame_shape(heap, interner, object) {
        if vector_length(heap, value) != Some(nrow) {
            return Err(EvalError::TypeError("invalid 'row.names' length").into());
        }
        let chars = coercion::coerce_character(heap, interner, value)?;
        let mut duplicates = std::collections::BTreeSet::new();
        let mut seen = std::collections::HashSet::new();
        let mut missing = false;
        if let Some(RObject::String(names)) = heap.object(chars) {
            for &name in names {
                let text = interner.string_text(name);
                missing |= text == "\0NA";
                if !seen.insert(text) {
                    duplicates.insert(text);
                }
            }
        }
        if !duplicates.is_empty() {
            let labels: Vec<_> = duplicates
                .into_iter()
                .filter(|&text| text != "\0NA")
                .map(str::to_owned)
                .collect();
            let noun = if labels.len() == 1 { "value" } else { "values" };
            let rendered = attributes::squote_joined(heap, interner, &labels);
            let message = format!("non-unique {noun} when setting 'row.names': {rendered}");
            conditions::signal_warning_without_call(heap, interner, &message, caller_env)?;
            return Err(EvalError::TypeError("duplicate 'row.names' are not allowed").into());
        }
        if missing {
            return Err(
                EvalError::TypeError("missing values in 'row.names' are not allowed").into(),
            );
        }
    }
    copy_with_attrib(heap, interner, object, "row.names", value).map_err(RSignal::from)
}
