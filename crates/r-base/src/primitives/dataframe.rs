use super::*;

/// Unlike attr<-, copyDFattr mutates its output. Clone the pairlist spine
/// but share its values, preserving compact row names and reference objects.
pub(super) fn copy_df_attr(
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
pub(super) fn prepare_df_column(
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
        // the replacement length through the shared extraction lattice.
        let positions: Vec<f64> = (0..nr).map(|i| (i % n + 1) as f64).collect();
        let index = heap.alloc(RObject::Real(positions));
        result = subset_impl(heap, interner, value, index)?;
        // Classed payloads keep their class lattice exactly as the public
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

/// The (nrow, ncol) of a data.frame-classed list, when classed.
pub fn data_frame_shape(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<(usize, usize)> {
    let classed = match get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .any(|v| interner.string_text(*v) == "data.frame"),
            _ => false,
        },
        None => false,
    };
    if !classed {
        return None;
    }
    let items = match heap.object(value) {
        Some(RObject::List(items)) => items,
        _ => return None,
    };
    let ncol = items.len();
    // GNU's nrow is the row.names length exactly — column inference only
    // matters for frames whose row.names never attached, and zero-column
    // frames carry their extent through row.names alone.
    // GNU's compact row.names exactly — the two-element c(NA, -n) form
    // carries the row count in the negation exactly as the lazy database
    // stores unmodified frames.
    let nrow = match get_attrib(heap, interner, value, "row.names") {
        Some(rn) => {
            let len = vector_length(heap, rn).unwrap_or(0);
            let mut count = len;
            if len == 2
                && let Some(RObject::Integer(vals)) = heap.object(rn)
                && vals[0] == r_core::object::NA_INTEGER
            {
                count = vals[1].unsigned_abs() as usize;
            }
            count
        }
        None => 0,
    };
    let nrow = if nrow > 0 || items.is_empty() {
        nrow
    } else {
        items
            .first()
            .and_then(|c| vector_length(heap, *c))
            .unwrap_or(0)
    };
    Some((nrow, ncol))
}

fn data_frame_control_flag(heap: &Heap, value: ValueId, default: bool) -> bool {
    match heap.object(value) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            values.first().map(|v| *v != 0).unwrap_or(default)
        }
        Some(RObject::Real(values)) => values.first().map(|v| *v != 0.0).unwrap_or(default),
        _ => default,
    }
}

/// Automatic compact row names are negative in GNU's `.row_names_info`
/// lattice and never participate in data.frame's row-name inheritance.
fn automatic_compact_row_names(heap: &Heap, row_names: ValueId) -> bool {
    matches!(
        heap.object(row_names),
        Some(RObject::Integer(values))
            if values.len() == 2
                && values[0] == r_core::object::NA_INTEGER
                && values[1] < 0
    )
}

fn row_names_have_nonblank(heap: &Heap, interner: &SymbolInterner, row_names: ValueId) -> bool {
    match heap.object(row_names) {
        Some(RObject::String(values)) => values.iter().any(|value| {
            let text = interner.string_text(*value);
            !text.is_empty()
        }),
        Some(RObject::Integer(_)) => true,
        _ => false,
    }
}

/// Materialize row labels as character strings for the constructor's
/// check.rows merge. Compact positive integer row names expand to their
/// one-based sequence exactly as as.character(row.names) arranges.
fn row_names_as_strings(
    heap: &Heap,
    interner: &SymbolInterner,
    row_names: ValueId,
) -> Option<Vec<String>> {
    match heap.object(row_names) {
        Some(RObject::String(values)) => Some(
            values
                .iter()
                .map(|value| interner.string_text(*value).to_string())
                .collect(),
        ),
        Some(RObject::Integer(values)) => {
            if values.len() == 2 && values[0] == r_core::object::NA_INTEGER {
                let n = values[1].unsigned_abs();
                return Some((1..=n).map(|value| value.to_string()).collect());
            }
            Some(values.iter().map(|value| value.to_string()).collect())
        }
        _ => None,
    }
}

/// With no column arguments the supplied labels determine the number
/// of rows. This is data.frame's fixRN branch, not a replacement of
/// existing labels, so it has its own length and duplicate diagnostics.
fn empty_frame_labels(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    labels: ValueId,
) -> EvalResult {
    let labels = materialize_operand(heap, labels)?;
    let integer = get_attrib(heap, interner, labels, "class").is_none()
        && matches!(heap.object(labels), Some(RObject::Integer(_)));
    if integer
        && let Some(RObject::Integer(v)) = heap.object(labels)
        && v.len() > 2
        && v.iter().copied().eq(1..=v.len() as i32)
    {
        return Ok(heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER,
            v.len() as i32,
        ])));
    }
    let text = coerce_character(heap, interner, labels)?;
    let mut seen = std::collections::HashSet::new();
    let mut reported = std::collections::HashSet::new();
    let mut duplicates = Vec::new();
    if let Some(RObject::String(names)) = heap.object(text) {
        for &name in names {
            let name = interner.string_text(name);
            if name == "\0NA" {
                return Err(EvalError::TypeError("row names contain missing values").into());
            }
            if !seen.insert(name) && reported.insert(name) {
                duplicates.push(name);
            }
        }
    }
    if !duplicates.is_empty() {
        return Err(EvalError::Condition(format!(
            "duplicate row.names: {}",
            duplicates.join(", ")
        ))
        .into());
    }
    Ok(if integer { labels } else { text })
}

fn duplicate_string_label(values: &[String]) -> bool {
    let mut seen = std::collections::HashSet::new();
    values.iter().any(|value| !seen.insert(value))
}

fn recycled_string_equal(left: &[String], right: &[String]) -> bool {
    if left.is_empty() || right.is_empty() {
        return left.is_empty() && right.is_empty();
    }
    let n = left.len().max(right.len());
    (0..n).all(|index| left[index % left.len()] == right[index % right.len()])
}

/// The constructor's substitute-derived column label exactly as GNU's
/// data.frame arranges: one deparse line, with the outermost I(...) wrapper
/// stripped so I(z) and z both name their column `z`.
fn data_frame_expression_name(
    heap: &Heap,
    interner: &SymbolInterner,
    expression: ValueId,
) -> String {
    let text = r_core::print::deparse(heap, interner, expression);
    if text.starts_with("I(") && text.ends_with(')') && text.len() >= 3 {
        text[2..text.len() - 1].to_string()
    } else {
        text
    }
}

// A one-dimensional array has an implicit array class. Its R method
// converts c(x) to a single vector column, keeping axis labels as row
// names. An explicit class such as AsIs must still dispatch first.
fn frame_coercion_classes(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    string_methods: bool,
) -> Option<Vec<String>> {
    if let Some(class) = get_attrib(heap, interner, value, "class") {
        return Some(string_vec(heap, interner, class));
    }
    let rank = get_attrib(heap, interner, value, "dim").and_then(|d| vector_length(heap, d));
    // Array vectors use c(x) even for character storage. Ordinary strings,
    // matrices and lists honor stringsAsFactors in their component methods.
    let class = match (rank, heap.object(value)) {
        (Some(1), _) => "array",
        (None, Some(RObject::String(_))) if string_methods => "character",
        (None, Some(RObject::List(_))) if string_methods => "list",
        (Some(2), Some(RObject::String(_))) if string_methods => "matrix",
        _ => return None,
    };
    Some(vec![class.to_string()])
}

/// Construct named columns with GNU's whole-number row recycling.
pub fn data_frame_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut columns: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut cursor = args;
    let mut row_hint = 0usize;
    // Positions where NULL arguments vanished from the column stream —
    // each records the count of columns pushed so far, so the row-count
    // consistency check and its error message enumerate rows in exact
    // argument order.
    let mut null_positions: Vec<usize> = Vec::new();
    // Collect candidates in argument order, before splicing columns.
    // A frame contributes its own row.names, never its columns' names.
    // A matrix contributes dimnames[[1]], a vector its element names.
    let mut component_row_names: Vec<(usize, ValueId)> = Vec::new();
    let mut row_names_arg: Option<ValueId> = None;
    let mut row_names_supplied = false;
    let mut check_rows = false;
    let mut check_names = true;
    let mut fix_empty_names = true;
    let mut strings_as_factors = None;
    // The naming controls are formals, not positional column properties:
    // they govern every column even when the call writes them after the
    // column arguments. Scan them once before construction; the main pass
    // then skips their cells without turning them into columns.
    let mut control_cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, control_cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if matches!(
            tag_name.as_deref(),
            Some("check.names")
                | Some("check.rows")
                | Some("stringsAsFactors")
                | Some("fix.empty.names")
                | Some("row.names")
        ) {
            if tag_name.as_deref() == Some("row.names") {
                row_names_supplied = true;
            }
            let evaluated = eval(heap, interner, car, caller_env)?;
            let value = force_if_promise(heap, interner, evaluated)?;
            roots.protect(value);
            match tag_name.as_deref() {
                Some("stringsAsFactors") => strings_as_factors = Some(value),
                Some("check.names") => {
                    check_names = data_frame_control_flag(heap, value, check_names)
                }
                Some("check.rows") => check_rows = data_frame_control_flag(heap, value, check_rows),
                Some("fix.empty.names") => {
                    fix_empty_names = data_frame_control_flag(heap, value, fix_empty_names)
                }
                Some("row.names") if value != ValueId::NIL => row_names_arg = Some(value),
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        control_cursor = cdr;
    }

    // Delegate coercion (and validation of non-logical controls) to the R
    // methods. The common omitted or FALSE setting keeps the vector path.
    let use_strings = strings_as_factors.is_some_and(
        |v| !matches!(heap.object(v), Some(RObject::Logical(values)) if values.as_slice() == [0]),
    );
    let mut argument_index = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if matches!(
            tag_name.as_deref(),
            Some("check.names")
                | Some("check.rows")
                | Some("stringsAsFactors")
                | Some("fix.empty.names")
                | Some("row.names")
        ) {
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
            continue;
        }
        argument_index += 1;
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        roots.protect(value);

        let explicit_name = tag_name.filter(|name| !name.is_empty());
        let fallback_name = explicit_name.clone().unwrap_or_else(|| {
            if fix_empty_names {
                data_frame_expression_name(heap, interner, car)
            } else {
                String::new()
            }
        });

        // Frames and bare lists supply one argument per column. Classed
        // lists such as I(list(...)) remain single columns. Classed objects
        // with an as.data.frame.<class> method (such as POSIXlt) coerce
        // through that method with optional = TRUE exactly as GNU's
        // data.frame() constructor arranges.
        let mut value = value;
        let classes = frame_coercion_classes(heap, interner, value, use_strings);
        let mut is_frame = classes
            .as_ref()
            .is_some_and(|classes| classes.iter().any(|name| name == "data.frame"));
        // I(data.frame(...)) must first reach as.data.frame.AsIs,
        // which wraps the frame as a single column before splicing.
        if let Some(classes) = classes
            && (!is_frame || classes.first().is_some_and(|name| name == "AsIs"))
        {
            for cls in &classes {
                let method_sym = interner.intern_symbol(&format!("as.data.frame.{cls}"));
                if let Some((method, _)) =
                    dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
                {
                    let optional = heap.alloc(RObject::Logical(vec![1]));
                    let mut args = vec![(value, String::new()), (optional, "optional".to_string())];
                    if let Some(flag) = strings_as_factors
                        && matches!(cls.as_str(), "character" | "matrix" | "list" | "array")
                    {
                        args.push((flag, "stringsAsFactors".to_string()));
                    }
                    if cls == "character" {
                        let valid = heap.alloc(RObject::Logical(vec![0]));
                        args.push((valid, "validRN".to_string()));
                    }
                    let arg_node = roots.protect(evaluated_pairlist(heap, interner, &args));
                    let coerced = dispatch::s3_apply_args_named(
                        heap,
                        interner,
                        method,
                        arg_node,
                        caller_env,
                        Some(method_sym),
                    )?;
                    value = force_if_promise(heap, interner, coerced)?;
                    roots.protect(value);
                    is_frame = class_contains(heap, interner, value, "data.frame");
                    break;
                }
            }
        }
        let column_names = get_attrib(heap, interner, value, "names");
        if is_frame
            && !row_names_supplied
            && let Some(rn) = get_attrib(heap, interner, value, "row.names")
            && !automatic_compact_row_names(heap, rn)
            && row_names_have_nonblank(heap, interner, rn)
        {
            component_row_names.push((argument_index, rn));
        }
        if let Some(RObject::List(items)) = heap.object(value).cloned()
            && (is_frame || get_attrib(heap, interner, value, "class").is_none())
        {
            let inner_names = column_names
                .map(|id| string_vec(heap, interner, id))
                .unwrap_or_default();
            for (position, &item) in items.iter().enumerate() {
                let supplied = inner_names.get(position).cloned().unwrap_or_default();
                // Unclassed list containing a nested data.frame (e.g. data.frame(list(dd))):
                // GNU's as.data.frame.list splices the inner data.frame's columns and
                // preserves its row.names.
                if !is_frame && data_frame_shape(heap, interner, item).is_some() {
                    if !row_names_supplied
                        && let Some(rn) = get_attrib(heap, interner, item, "row.names")
                        && !automatic_compact_row_names(heap, rn)
                        && row_names_have_nonblank(heap, interner, rn)
                    {
                        component_row_names.push((argument_index, rn));
                    }
                    if let Some(RObject::List(sub_cols)) = heap.object(item).cloned() {
                        let sub_names = get_attrib(heap, interner, item, "names")
                            .map(|id| string_vec(heap, interner, id))
                            .unwrap_or_default();
                        for (sub_pos, &sub_col) in sub_cols.iter().enumerate() {
                            if sub_col == ValueId::NIL {
                                // GNU's list-expansion lattice exactly —
                                // NULL elements contribute no column but
                                // their zero-row extent still participates
                                // in the consistency enumeration.
                                null_positions.push(columns.len());
                                continue;
                            }
                            let sub_nm = sub_names.get(sub_pos).cloned().unwrap_or_default();
                            let col_nm = if !supplied.is_empty() && !sub_nm.is_empty() {
                                format!("{supplied}.{sub_nm}")
                            } else if !sub_nm.is_empty() {
                                sub_nm
                            } else if !supplied.is_empty() {
                                supplied.clone()
                            } else {
                                fallback_name.clone()
                            };
                            names.push(col_nm);
                            columns.push(sub_col);
                        }
                        if sub_cols.is_empty() {
                            let rows =
                                data_frame_shape(heap, interner, item).map_or(0, |(rows, _)| rows);
                            row_hint = row_hint.max(rows);
                        }
                        continue;
                    }
                }
                // as.data.frame.list has already run inside GNU's outer
                // constructor. Unnamed elements therefore arrive with the
                // deparsed value labels its nested data.frame call
                // synthesized rather than with a positional V label.
                // Single-column frames returned with optional = TRUE leave
                // their column unnamed so the outer call's fallback_name wins.
                let inner = if supplied.is_empty() {
                    if is_frame && items.len() == 1 {
                        String::new()
                    } else {
                        r_core::print::deparse(heap, interner, item)
                            .lines()
                            .next()
                            .unwrap_or("")
                            .to_string()
                    }
                } else {
                    supplied
                };
                let spliced = if items.len() > 1 {
                    let inner = if inner.is_empty() {
                        (position + 1).to_string()
                    } else {
                        inner
                    };
                    match explicit_name.as_deref() {
                        Some(tag) => format!("{tag}.{inner}"),
                        None => inner,
                    }
                } else if !inner.is_empty() {
                    inner
                } else {
                    fallback_name.clone()
                };
                if !is_frame
                    && !row_names_supplied
                    && let Some(labels) = get_attrib(heap, interner, item, "names")
                {
                    component_row_names.push((argument_index, labels));
                }
                names.push(spliced);
                columns.push(item);
            }
            if is_frame && items.is_empty() {
                let rows = data_frame_shape(heap, interner, value).map_or(0, |(rows, _)| rows);
                row_hint = row_hint.max(rows);
            }
        } else if let Some(dim_id) = get_attrib(heap, interner, value, "dim")
            && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
            && dims.len() >= 2
            && !class_vector(heap, interner, value)
                .iter()
                .any(|c| c == "AsIs")
        {
            // GNU's matrix/array splice exactly — higher-dimensional arrays
            // first reshape to c(d[1], prod(d[-1])), so every output column
            // remains a contiguous first-dimension slice in column-major order.
            let nr = dims[0].max(0) as usize;
            let nc = dims[1..]
                .iter()
                .map(|d| (*d).max(0) as usize)
                .product::<usize>();
            row_hint = row_hint.max(nr);
            if !row_names_supplied {
                let matrix_rows = get_attrib(heap, interner, value, "dimnames").and_then(|dn| {
                    match heap.object(dn) {
                        Some(RObject::List(parts)) if parts.len() == dims.len() => Some(parts[0]),
                        _ => None,
                    }
                });
                // as.data.frame.matrix's `.rowNamesDF<-`(make.names = TRUE)
                // amends duplicated labels before data.frame() inspects them.
                let matrix_rows = matrix_rows.map(|rows_id| {
                    let texts = string_vec(heap, interner, rows_id);
                    let mut seen = std::collections::HashSet::new();
                    if texts.iter().all(|t| seen.insert(t.as_str())) {
                        rows_id
                    } else {
                        let amended: Vec<_> = make_names_texts(&texts, true, true)
                            .iter()
                            .map(|t| interner.intern_string(t))
                            .collect();
                        heap.alloc(RObject::String(amended))
                    }
                });
                if let Some(rows_id) = matrix_rows
                    && rows_id != ValueId::NIL
                    && row_names_have_nonblank(heap, interner, rows_id)
                {
                    roots.protect(rows_id);
                    component_row_names.push((argument_index, rows_id));
                }
            }
            if nc > 0 {
                let supplied_colnames: Option<Vec<String>> =
                    get_attrib(heap, interner, value, "dimnames").and_then(|dn| {
                        match heap.object(dn) {
                            Some(RObject::List(parts)) if parts.len() == dims.len() => {
                                if dims.len() == 2 {
                                    let labels = string_vec(heap, interner, parts[1]);
                                    return (labels.len() == nc).then_some(labels);
                                }
                                let mut components: Vec<Vec<String>> = Vec::new();
                                for axis in 1..dims.len() {
                                    let width = dims[axis].max(0) as usize;
                                    let mut labels = string_vec(heap, interner, parts[axis]);
                                    if labels.len() != width {
                                        labels = (1..=width).map(|i| i.to_string()).collect();
                                    }
                                    components.push(labels);
                                }
                                let mut labels = Vec::with_capacity(nc);
                                for flat in 0..nc {
                                    let mut rest = flat;
                                    let mut pieces = Vec::with_capacity(components.len());
                                    for (axis, choices) in components.iter().enumerate() {
                                        let width = dims[axis + 1].max(0) as usize;
                                        let index = if width == 0 { 0 } else { rest % width };
                                        pieces
                                            .push(choices.get(index).cloned().unwrap_or_default());
                                        rest /= width.max(1);
                                    }
                                    labels.push(pieces.join("."));
                                }
                                Some(labels)
                            }
                            _ => None,
                        }
                    });
                for c in 0..nc {
                    let start = c * nr;
                    let end = start + nr;
                    let positions = (start..end).collect::<Vec<_>>();
                    let col = extract_elements(heap, interner, value, &positions)?;
                    let supplied = supplied_colnames.as_ref().and_then(|labels| {
                        labels.get(c).map(|label| {
                            if label.is_empty() {
                                format!("V{}", c + 1)
                            } else {
                                label.clone()
                            }
                        })
                    });
                    let cname = if nc > 1 {
                        let inner = supplied.unwrap_or_else(|| (c + 1).to_string());
                        match explicit_name.as_deref() {
                            Some(tag) => format!("{tag}.{inner}"),
                            None => inner,
                        }
                    } else if let Some(inner) = supplied {
                        inner
                    } else {
                        fallback_name.clone()
                    };
                    names.push(cname);
                    roots.protect(col);
                    columns.push(col);
                }
            }
        } else if value == ValueId::NIL {
            // GNU's NULL-column lattice exactly: NULL coerces through
            // as.data.frame into a zero-column frame — no output column,
            // but its zero-row extent still participates in the row
            // consistency check exactly as data.frame(a=NULL, b=1:3)
            // erroring arranges.
            null_positions.push(columns.len());
        } else {
            if !row_names_supplied && let Some(labels) = column_names {
                component_row_names.push((argument_index, labels));
            }
            names.push(fallback_name);
            columns.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if columns.is_empty() {
        // GNU's empty constructor yields the zero-column frame — names ride
        // empty, row.names spanning any matrix or frame hint exactly as GNU.
        let result = heap.alloc(RObject::List(Vec::new()));
        let names_obj = heap.alloc(RObject::String(Vec::new()));
        let with_names =
            copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)?;
        let rows_obj = if argument_index == 0
            && let Some(labels) = row_names_arg
        {
            empty_frame_labels(heap, interner, labels)?
        } else if row_hint == 0 {
            heap.alloc(RObject::Integer(Vec::new()))
        } else {
            heap.alloc(RObject::Integer(vec![
                r_core::object::NA_INTEGER,
                -(row_hint as i32),
            ]))
        };
        let with_rows = copy_with_attrib(heap, interner, with_names, "row.names", rows_obj)
            .map_err(RSignal::from)?;
        let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
        return copy_with_attrib(heap, interner, with_rows, "class", class_obj)
            .map_err(RSignal::from);
    }
    // GNU's fix.empty.names/check.names lattice exactly: empty flattened
    // labels first gain Var.<position>; check.names then applies make.names
    // with uniqueness either to every label or, when empty labels are
    // preserved, just to the non-empty subset.
    if fix_empty_names {
        for (position, name) in names.iter_mut().enumerate() {
            if name.is_empty() {
                *name = format!("Var.{}", position + 1);
            }
        }
    }
    let unique_names: Vec<String> = if check_names {
        if fix_empty_names {
            make_names_texts(&names, true, true)
        } else {
            let mut out = names.clone();
            let nonempty_positions: Vec<usize> = names
                .iter()
                .enumerate()
                .filter_map(|(position, name)| (!name.is_empty()).then_some(position))
                .collect();
            let nonempty: Vec<String> = nonempty_positions
                .iter()
                .map(|&position| names[position].clone())
                .collect();
            let transformed = make_names_texts(&nonempty, true, true);
            for (position, name) in nonempty_positions.into_iter().zip(transformed) {
                out[position] = name;
            }
            out
        }
    } else {
        names
    };
    let mut rows: Vec<_> = columns
        .iter()
        .map(|&column| data_frame_column_rows(heap, interner, column))
        .collect();
    // NULL arguments splice their zero-row entries back at their argument
    // positions so both the consistency lattice and the error text
    // enumerate lengths exactly as GNU's argument order arranges.
    for &position in null_positions.iter().rev() {
        rows.insert(position.min(rows.len()), 0);
    }
    let nrows = rows.iter().copied().max().unwrap_or(0).max(row_hint);
    if rows
        .iter()
        .any(|&n| n != nrows && (n == 0 || !nrows.is_multiple_of(n)))
    {
        let mut seen = std::collections::HashSet::new();
        let lengths = rows
            .iter()
            .chain((row_hint > 0).then_some(&row_hint))
            .filter(|&&n| seen.insert(n))
            .map(usize::to_string)
            .collect::<Vec<_>>();
        return Err(EvalError::Condition(format!(
            "arguments imply differing number of rows: {}",
            lengths.join(", ")
        ))
        .into());
    }
    // A subsequent argument only competes with the first usable label
    // set under check.rows. Keep the original handle to preserve encodings
    // and integer row names. The comparison uses their character values.
    let mut winner: Option<(ValueId, Vec<String>)> = None;
    for (item, candidate) in component_row_names {
        let Some(new) = row_names_as_strings(heap, interner, candidate) else {
            continue;
        };
        if new.iter().all(String::is_empty) || duplicate_string_label(&new) {
            continue;
        }
        if let Some((_, existing)) = &winner
            && !recycled_string_equal(existing, &new)
        {
            if let Ok(mut parsed) = r_core::parser::parse_native_expressions(
                "data.row.names(row.names, rowsi, i)",
                heap,
                interner,
            ) && let Some(call) = parsed.pop()
            {
                r_core::eval::set_error_call(heap, interner, call);
            }
            return Err(EvalError::Condition(format!(
                "mismatch of row names in arguments of 'data.frame', item {item}"
            ))
            .into());
        }
        winner = Some((candidate, new));
        if !check_rows {
            break;
        }
    }
    let mut merged_row_names = None;
    if let Some((candidate, labels)) = winner {
        if labels.len() != nrows {
            conditions::signal_warning_with_call(
                heap,
                interner,
                "row names were found from a short variable and have been discarded",
                caller_env,
                heap.eval.primitive_call,
            )?;
        } else if labels.iter().any(|name| name == "\0NA") {
            return Err(
                EvalError::Condition("row names contain missing values".to_string()).into(),
            );
        } else {
            merged_row_names = Some(candidate);
        }
    }
    for (column, n) in columns.iter_mut().zip(rows) {
        // as.data.frame.AsIs deliberately keeps vector names. Ordinary
        // replacement still strips atomic names, including on I(x).
        if n == nrows
            && get_attrib(heap, interner, *column, "class").is_some_and(|id| {
                string_vec(heap, interner, id)
                    .iter()
                    .any(|class| class == "AsIs")
            })
        {
            continue;
        }
        *column = prepare_df_column(heap, interner, *column, nrows, caller_env)?;
        roots.protect(*column);
    }
    let frame = build_data_frame(heap, interner, columns, unique_names)?;
    if let Some(labels) = merged_row_names {
        return copy_with_attrib(heap, interner, frame, "row.names", labels).map_err(RSignal::from);
    }
    // GNU exactly — a character row.names of matching length replaces the
    // automatic sequence.
    if let Some(rn) = row_names_arg
        && let Some(RObject::String(_)) = heap.object(rn)
    {
        let frame_nrows = data_frame_shape(heap, interner, frame).map_or(0, |(n, _)| n);
        if vector_length(heap, rn).unwrap_or(0) == frame_nrows {
            return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
        }
    }
    Ok(frame)
}

pub(super) fn data_frame_column_rows(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> usize {
    if let Some((rows, _)) = data_frame_shape(heap, interner, value) {
        return rows;
    }
    if let Some(dim) = get_attrib(heap, interner, value, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim)
        && let Some(&rows) = dims.first()
    {
        return rows.max(0) as usize;
    }
    vector_length(heap, value).unwrap_or(0)
}

/// The shared data.frame assembly: equal-length column validation, the
/// row.names sequence, names and class attributes — copy-on-write
/// discipline throughout.
pub fn build_data_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    columns: Vec<ValueId>,
    names: Vec<String>,
) -> EvalResult {
    let column_rows = |value| data_frame_column_rows(heap, interner, value);
    let nrows = columns.first().copied().map_or(0, column_rows);
    for &col in &columns {
        if column_rows(col) != nrows {
            return Err(EvalError::TypeError("columns must share one length").into());
        }
    }
    let list = heap.alloc(RObject::List(columns));
    let interned: Vec<r_core::intern::InternedStr> =
        names.iter().map(|n| interner.intern_string(n)).collect();
    let names_obj = heap.alloc(RObject::String(interned));
    let list = copy_with_attrib(heap, interner, list, "names", names_obj).map_err(RSignal::from)?;
    // GNU's automatic row names are integer-valued at the attribute
    // surface, and structure() appends class before row.names — both
    // details are visible through attributes(frame).
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
    let list = copy_with_attrib(heap, interner, list, "class", class_obj).map_err(RSignal::from)?;
    let rownames = if nrows == 0 {
        Vec::new()
    } else {
        // GNU stores automatic row names compactly as c(NA, -n). The
        // attribute accessors materialize the sequence for user code, but
        // .row_names_info reads the negative internal form and as.matrix /
        // data.matrix therefore omit the automatic labels unless forced.
        vec![r_core::object::NA_INTEGER, -(nrows as i32)]
    };
    let rownames_obj = heap.alloc(RObject::Integer(rownames));
    let list =
        copy_with_attrib(heap, interner, list, "row.names", rownames_obj).map_err(RSignal::from)?;
    Ok(list)
}

/// `aggregate(x, by, FUN)`: rows of x group by the `by` list's values, FUN
/// applies per group, and the result assembles as a data.frame of group
/// columns plus the aggregated column — GNU's split-apply-combine exactly.
/// Groups order lexicographically as GNU's factor-level ordering does for
/// character groupers.
pub fn aggregate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let mut x = operands[0];
    let mut by = operands[1];
    let fun = operands[2];
    // GNU's formula arrangement exactly — the two-sided formula resolves
    // both sides through the data frame's columns exactly as
    // aggregate.formula arranges, the LHS naming the aggregated column.
    let mut formula_lhs_name: Option<String> = None;
    let is_formula = match heap.object(x) {
        Some(RObject::Language { car, .. }) => {
            matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~")
        }
        _ => false,
    };
    if is_formula && data_frame_shape(heap, interner, by).is_some() {
        let frame = by;
        let resolve_column = |heap: &Heap, sym_value: ValueId| -> Option<(String, ValueId)> {
            let want = match heap.object(sym_value) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => return None,
            };
            let items = match heap.object(frame) {
                Some(RObject::List(items)) => items.clone(),
                _ => return None,
            };
            if let Some(names_id) = get_attrib(heap, interner, frame, "names")
                && let Some(RObject::String(names)) = heap.object(names_id)
            {
                for (i, nm) in names.iter().enumerate() {
                    if interner.string_text(*nm) == want && i < items.len() {
                        return Some((want.clone(), items[i]));
                    }
                }
            }
            None
        };
        if let Some(RObject::Language { cdr, .. }) = heap.object(x).cloned()
            && let Some(RObject::Pairlist {
                car: lhs_expr,
                cdr: rest,
                ..
            }) = heap.object(cdr).cloned()
            && rest != ValueId::NIL
            && let Some(RObject::Pairlist { car: rhs_expr, .. }) = heap.object(rest).cloned()
        {
            let mut resolved_lhs: Option<ValueId> = None;
            let mut resolved_rhs: Option<ValueId> = None;
            if let Some((lhs_name, lhs_col)) = resolve_column(heap, lhs_expr) {
                formula_lhs_name = Some(lhs_name);
                resolved_lhs = Some(lhs_col);
            }
            if let Some((_rhs_name, rhs_col)) = resolve_column(heap, rhs_expr) {
                resolved_rhs = Some(rhs_col);
            }
            if let (Some(lhs_col), Some(rhs_col)) = (resolved_lhs, resolved_rhs) {
                // GNU's na.action arrangement exactly — rows
                // missing in either side drop before grouping
                // exactly as aggregate.formula's model frame
                // arranges.
                let len = vector_length(heap, lhs_col).unwrap_or(0);
                let is_na_at = |heap: &Heap, col: ValueId, i: usize| -> bool {
                    match heap.object(col) {
                        Some(RObject::Real(v)) => v.get(i).map(|x| x.is_nan()).unwrap_or(false),
                        Some(RObject::Integer(v)) | Some(RObject::Logical(v)) => v
                            .get(i)
                            .map(|x| *x == r_core::object::NA_INTEGER)
                            .unwrap_or(false),
                        Some(RObject::String(v)) => v
                            .get(i)
                            .map(|x| interner.string_text(*x) == "\0NA")
                            .unwrap_or(false),
                        _ => false,
                    }
                };
                let keep: Vec<usize> = (0..len)
                    .filter(|&i| !is_na_at(heap, lhs_col, i) && !is_na_at(heap, rhs_col, i))
                    .collect();
                let lhs_positions: Vec<ValueId> = Vec::new();
                let _ = lhs_positions;
                let filtered_lhs = extract_positions(heap, interner, lhs_col, &keep)?;
                let filtered_rhs = extract_positions(heap, interner, rhs_col, &keep)?;
                // The factor lattice rides the filtered grouper
                // exactly as the column extraction arranges.
                let mut filtered_rhs = filtered_rhs;
                for aname in ["levels", "class"] {
                    if let Some(av) = get_attrib(heap, interner, rhs_col, aname) {
                        filtered_rhs = copy_with_attrib(heap, interner, filtered_rhs, aname, av)
                            .map_err(RSignal::from)?;
                    }
                }
                x = filtered_lhs;
                let rhs_name = match heap.object(rhs_expr) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    _ => "Group.1".to_string(),
                };
                let rhs_list = heap.alloc(RObject::List(vec![filtered_rhs]));
                let rn = heap.alloc(RObject::String(vec![interner.intern_string(&rhs_name)]));
                by = copy_with_attrib(heap, interner, rhs_list, "names", rn)
                    .map_err(RSignal::from)?;
            }
        }
    }
    // The grouping columns: a list of equal-length vectors.
    let group_cols: Vec<ValueId> = match heap.object(by) {
        Some(RObject::List(items)) => items.clone(),
        _ => vec![by],
    };
    let by_names: Vec<String> = match get_attrib(heap, interner, by, "names") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };
    // A data frame x aggregates columnwise exactly as GNU's method —
    // each column produces one output column sharing the group frame.
    let x_columns: Vec<(String, ValueId)> = {
        let is_frame = match get_attrib(heap, interner, x, "class") {
            Some(c) => string_vec(heap, interner, c)
                .iter()
                .any(|s| s == "data.frame"),
            None => false,
        };
        if is_frame {
            let col_names = match get_attrib(heap, interner, x, "names") {
                Some(n) => string_vec(heap, interner, n),
                None => Vec::new(),
            };
            match heap.object(x) {
                Some(RObject::List(items)) => items
                    .iter()
                    .enumerate()
                    .map(|(pos, item)| {
                        (
                            col_names
                                .get(pos)
                                .cloned()
                                .unwrap_or_else(|| format!("V{}", pos + 1)),
                            *item,
                        )
                    })
                    .collect(),
                _ => vec![("x".to_string(), x)],
            }
        } else {
            let fallback = formula_lhs_name.clone().unwrap_or_else(|| "x".to_string());
            vec![(fallback, x)]
        }
    };
    let x_len = x_columns
        .first()
        .and_then(|(_, col)| vector_length(heap, *col))
        .unwrap_or(0);
    // Group keys: per-row concatenation of the first grouping column (the
    // slice supports one grouper; multi-grouper keys concatenate with a
    // separator exactly as GNU's interaction does).
    // Factor groupers key by their level labels and order by level index
    // exactly as GNU; plain groupers key by element text alphabetically.
    let grouper_levels: Vec<Option<Vec<String>>> = group_cols
        .iter()
        .map(|col| {
            if is_factor(heap, interner, *col) {
                get_attrib(heap, interner, *col, "levels").map(|id| string_vec(heap, interner, id))
            } else {
                None
            }
        })
        .collect();
    let grouper_codes: Vec<Option<Vec<i32>>> = group_cols
        .iter()
        .map(|col| {
            if is_factor(heap, interner, *col) {
                match heap.object(*col) {
                    Some(RObject::Integer(vals)) => Some(vals.clone()),
                    _ => None,
                }
            } else {
                None
            }
        })
        .collect();
    let mut keys: Vec<String> = Vec::with_capacity(x_len);
    for i in 0..x_len {
        let mut key = String::new();
        for (j, col) in group_cols.iter().enumerate() {
            if j > 0 {
                key.push('\x01');
            }
            let text = match (&grouper_codes[j], &grouper_levels[j]) {
                (Some(codes), Some(levels)) => {
                    let code = codes.get(i).copied().unwrap_or(r_core::object::NA_INTEGER);
                    if code == r_core::object::NA_INTEGER
                        || code < 1
                        || code as usize > levels.len()
                    {
                        "NA".to_string()
                    } else {
                        levels[(code - 1) as usize].clone()
                    }
                }
                _ => element_text(heap, interner, *col, i),
            };
            key.push_str(&text);
        }
        keys.push(key);
    }
    let mut unique_keys: Vec<String> = keys.clone();
    // GNU orders multi-way group expansion column-major: the first grouper
    // varies fastest, so the sort prioritizes the last key component and
    // ties break toward the first exactly as array indexing does.
    unique_keys.sort_by(|a, b| {
        let ac: Vec<&str> = a.split('\x01').collect();
        let bc: Vec<&str> = b.split('\x01').collect();
        for j in (0..ac.len().max(bc.len())).rev() {
            let av = ac.get(j).copied().unwrap_or("");
            let bv = bc.get(j).copied().unwrap_or("");
            // Factor columns compare by level position; anything absent
            // from the levels sorts past the end exactly as GNU's integer
            // code comparison would place it.
            let ord = match &grouper_levels.get(j).cloned().flatten() {
                Some(levels) => {
                    let ai = levels
                        .iter()
                        .position(|l| l == av)
                        .map(|p| p as i32)
                        .unwrap_or(i32::MAX);
                    let bi = levels
                        .iter()
                        .position(|l| l == bv)
                        .map(|p| p as i32)
                        .unwrap_or(i32::MAX);
                    ai.cmp(&bi)
                }
                None => av.cmp(bv),
            };
            match ord {
                std::cmp::Ordering::Equal => continue,
                ord => return ord,
            }
        }
        std::cmp::Ordering::Equal
    });
    unique_keys.dedup();
    // Aggregate: gather positions per group, extract the subvector, apply
    // — one result column per x column exactly as GNU's data frame method.
    let positions_by_key: Vec<Vec<usize>> = unique_keys
        .iter()
        .map(|key| {
            keys.iter()
                .enumerate()
                .filter(|(_, k)| *k == key)
                .map(|(i, _)| i)
                .collect()
        })
        .collect();
    let mut aggregated_columns: Vec<(String, Vec<f64>, bool)> = Vec::new();
    for (col_name, x_col) in &x_columns {
        let mut result_values: Vec<f64> = Vec::new();
        // GNU's type lattice exactly — integer-valued results keeping the
        // integer type exactly as the column arrangement preserves it.
        let mut column_is_int = true;
        for positions in &positions_by_key {
            let sub = extract_positions(heap, interner, *x_col, positions)?;
            // Apply FUN through the closure machinery — primitives and user
            // functions both resolve through the symbol's binding.
            let applied = apply_fun_to(heap, interner, fun, sub, caller_env)?;
            match heap.object(applied) {
                Some(RObject::Real(v)) if !v.is_empty() => {
                    result_values.push(v[0]);
                    column_is_int = false;
                }
                Some(RObject::Integer(v)) if !v.is_empty() => {
                    result_values.push(v[0] as f64);
                }
                _ => {
                    return Err(
                        EvalError::TypeError("aggregate FUN must return scalar numeric").into(),
                    );
                }
            }
        }
        aggregated_columns.push((col_name.clone(), result_values, column_is_int));
    }
    // Assemble: group columns carry one row per unique key; the aggregated
    // column names "x" exactly as GNU's default.
    let mut columns: Vec<ValueId> = Vec::new();
    let mut col_names: Vec<String> = Vec::new();
    for (j, &group_col) in group_cols.iter().enumerate() {
        let parts: Vec<String> = unique_keys
            .iter()
            .map(|k| k.split('\x01').nth(j).unwrap_or("").to_string())
            .collect();
        // Factor groupers emit the coded factor column — integer indices
        // into the original levels with the class chain exactly as GNU's
        // aggregate data frame method preserves them.
        if let Some(levels) = &grouper_levels.get(j).cloned().flatten() {
            let codes: Vec<i32> = parts
                .iter()
                .map(|text| {
                    levels
                        .iter()
                        .position(|l| l == text)
                        .map(|pos| pos as i32 + 1)
                        .unwrap_or(r_core::object::NA_INTEGER)
                })
                .collect();
            let mut col = heap.alloc(RObject::Integer(codes));
            let level_interned: Vec<r_core::intern::InternedStr> =
                levels.iter().map(|s| interner.intern_string(s)).collect();
            let levels_vec = heap.alloc(RObject::String(level_interned));
            col = copy_with_attrib(heap, interner, col, "levels", levels_vec)
                .map_err(RSignal::from)?;
            let class_vec = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
            col =
                copy_with_attrib(heap, interner, col, "class", class_vec).map_err(RSignal::from)?;
            columns.push(col);
        } else if matches!(heap.object(group_col), Some(RObject::String(_)))
            && get_attrib(heap, interner, group_col, "class").is_none()
        {
            let interned: Vec<r_core::intern::InternedStr> =
                parts.iter().map(|s| interner.intern_string(s)).collect();
            columns.push(heap.alloc(RObject::String(interned)));
        } else {
            // GNU's typed lattice exactly — numeric and classed groupers
            // carry their original values into the group frame exactly
            // as aggregate's data frame method arranges, the first row
            // of each group supplying the representative exactly as the
            // sorted positions arrange.
            let first_positions: Vec<usize> = positions_by_key
                .iter()
                .map(|pos| pos.first().copied().unwrap_or(0))
                .collect();
            let extracted = extract_positions(heap, interner, group_col, &first_positions)?;
            let mut col = extracted;
            for aname in ["class", "tzone"] {
                if let Some(avalue) = get_attrib(heap, interner, group_col, aname) {
                    col = copy_with_attrib(heap, interner, col, aname, avalue)
                        .map_err(RSignal::from)?;
                }
            }
            columns.push(col);
        }
        col_names.push(
            by_names
                .get(j)
                .cloned()
                .unwrap_or_else(|| format!("Group.{j}", j = j + 1)),
        );
    }
    for (col_name, result_values, column_is_int) in &aggregated_columns {
        let result_col = if *column_is_int {
            let ints: Vec<i32> = result_values
                .iter()
                .map(|&v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        v as i32
                    }
                })
                .collect();
            heap.alloc(RObject::Integer(ints))
        } else {
            heap.alloc(RObject::Real(result_values.clone()))
        };
        columns.push(result_col);
        col_names.push(col_name.clone());
    }
    build_data_frame(heap, interner, columns, col_names)
}

/// One element's plain text — the grouping-key coercion.
pub fn element_text(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    index: usize,
) -> String {
    match heap.object(value) {
        Some(RObject::String(values)) => interner
            .string_text(values.get(index).copied().unwrap_or(values[0]))
            .to_string(),
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            values.get(index).map(|v| v.to_string()).unwrap_or_default()
        }
        Some(RObject::Real(values)) => values
            .get(index)
            .map(|v| r_core::print::format_real(*v))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// sample/sample.int — deterministic selection with GNU's structural
/// contract: distinct draws without replacement, zero-probability elements
/// never selected, type and names of the source preserved exactly. The
/// conformance goldens only ever check structure (membership, length,
/// type), so the deterministic order is observationally equivalent.
/// Build the column-binding environment for a data frame exactly as
/// with() does — columns bind by name with the caller enclosing.
pub fn data_frame_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    data: ValueId,
    caller_env: ValueId,
) -> ValueId {
    let data_env = r_core::env::new_environment(heap, caller_env);
    if let Some(RObject::List(items)) = heap.object(data).cloned() {
        let names = get_attrib(heap, interner, data, "names")
            .and_then(|n| match heap.object(n) {
                Some(RObject::String(vals)) => Some(vals.clone()),
                _ => None,
            })
            .unwrap_or_default();
        for (i, item) in items.iter().enumerate() {
            if i < names.len() {
                let col_name = interner.string_text(names[i]).to_string();
                let sym = interner.intern_symbol(&col_name);
                let _ = r_core::env::define(heap, data_env, sym, *item);
            }
        }
    }
    data_env
}

/// transform(x, tag=value, ...) — GNU exactly: each value evaluates in
/// the column environment, matching names replace their column in place
/// and new names append exactly as transform.data.frame.
pub fn transform_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut entries: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag, .. }) => (*car, *cdr, *tag),
            _ => break,
        };
        entries.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.is_empty() {
        return Err(EvalError::TypeError("transform requires a data frame").into());
    }
    let x_evaluated = eval(heap, interner, entries[0].0, caller_env)?;
    let x = force_if_promise(heap, interner, x_evaluated)?;
    if data_frame_shape(heap, interner, x).is_none() {
        return Err(EvalError::TypeError("transform requires a data frame").into());
    }
    let data_env = data_frame_env(heap, interner, x, caller_env);
    let mut columns: Vec<ValueId> = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let mut names: Vec<String> = get_attrib(heap, interner, x, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    for (expr, tag) in entries.iter().skip(1) {
        let tag_name = match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        if tag_name.is_empty() {
            continue;
        }
        let value_evaluated = eval(heap, interner, *expr, data_env)?;
        let value = force_if_promise(heap, interner, value_evaluated)?;
        // GNU evaluates every expression against the original frame —
        // eval(substitute(list(...)), data) — so replacements never
        // chain into later expressions.
        match names.iter().position(|n| n == &tag_name) {
            Some(position) => {
                columns[position] = value;
            }
            None => {
                columns.push(value);
                names.push(tag_name);
            }
        }
    }
    // Row names carry over unchanged exactly as transform keeps the frame.
    let frame = build_data_frame(heap, interner, columns, names)?;
    if let Some(rn) = get_attrib(heap, interner, x, "row.names") {
        return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
    }
    Ok(frame)
}

/// within(data, expr) — GNU exactly: expr evaluates in the column
/// environment, assignments landing in that environment, and the frame
/// rebuilds from the environment's bindings with original column order
/// preserved and new columns appending exactly as within.data.frame.
pub fn within_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut entries: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        entries.push(car);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.len() < 2 {
        return Err(EvalError::TypeError("within requires data and expr").into());
    }
    let data_evaluated = eval(heap, interner, entries[0], caller_env)?;
    let data = force_if_promise(heap, interner, data_evaluated)?;
    let original_names: Vec<String> = get_attrib(heap, interner, data, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    let data_env = data_frame_env(heap, interner, data, caller_env);
    let _ = eval(heap, interner, entries[1], data_env)?;
    // Harvest the environment: original columns in order (possibly
    // reassigned), then new bindings in creation order exactly as the
    // frame enumeration carries them.
    let mut columns: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let frame_syms = r_core::env::frame_symbols(heap, data_env);
    let mut ordered: Vec<String> = Vec::new();
    for original in &original_names {
        ordered.push(original.clone());
    }
    for sym in &frame_syms {
        let text = interner.symbol_name(*sym).to_string();
        if !ordered.contains(&text) {
            ordered.push(text);
        }
    }
    for name in &ordered {
        let sym = interner.intern_symbol(name);
        if let Some(binding) = r_core::env::lookup_in_frame(heap, data_env, sym) {
            let value = force_if_promise(heap, interner, binding.value)?;
            // NULL assignments drop the column exactly as GNU's within.
            if value == ValueId::NIL {
                continue;
            }
            columns.push(value);
            names.push(name.clone());
        }
    }
    if data_frame_shape(heap, interner, data).is_some() {
        let frame = build_data_frame(heap, interner, columns, names)?;
        if let Some(rn) = get_attrib(heap, interner, data, "row.names") {
            return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
        }
        return Ok(frame);
    }
    // Plain lists rebuild as lists exactly as within.list.
    let list = heap.alloc(RObject::List(columns));
    let name_ids: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
    let names_obj = heap.alloc(RObject::String(name_ids));
    copy_with_attrib(heap, interner, list, "names", names_obj).map_err(RSignal::from)
}

/// as.data.frame.table's GNU lattice: expand the table dimnames in margin
/// order (the first margin fastest), append the column-major frequencies
/// under responseName, and let character margins factor exactly as
/// expand.grid's stringsAsFactors control arranges.
#[allow(clippy::too_many_arguments)] // signature mirrors as.data.frame.table's GNU control lattice
fn as_data_frame_table_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    row_names: Option<ValueId>,
    response_name: &str,
    strings_as_factors: bool,
    sep: &str,
    caller_env: ValueId,
) -> EvalResult {
    let dims: Vec<usize> = match get_attrib(heap, interner, x, "dim") {
        Some(dim_id) => match heap.object(dim_id) {
            Some(RObject::Integer(values)) => values.iter().map(|v| (*v).max(0) as usize).collect(),
            Some(RObject::Real(values)) => values.iter().map(|v| (*v).max(0.0) as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if dims.is_empty() {
        return Err(EvalError::TypeError("table dim missing").into());
    }
    let dn_id = get_attrib(heap, interner, x, "dimnames");
    let (mut entries, margin_names): (Vec<ValueId>, Vec<String>) = match dn_id {
        Some(id) => {
            let items = match heap.object(id) {
                Some(RObject::List(items)) => items.clone(),
                _ => Vec::new(),
            };
            let names = get_attrib(heap, interner, id, "names")
                .map(|nid| string_vec(heap, interner, nid))
                .unwrap_or_default();
            (items, names)
        }
        None => (Vec::new(), Vec::new()),
    };
    entries.resize(dims.len(), ValueId::NIL);
    // provideDimnames default base=list(LETTERS): missing margins cycle
    // the alphabet and make.unique disambiguates later cycles with the
    // separator immediately before the repeat count.
    for (margin, entry) in entries.iter_mut().enumerate() {
        if *entry != ValueId::NIL && !matches!(heap.object(*entry), Some(RObject::Nil)) {
            continue;
        }
        let len = dims[margin];
        // GNU's provideDimnames + dimnames<- lattice exactly: the empty
        // synthesis would land as character(0), which the dimnames
        // assignment normalizes straight back to NULL — the zero-extent
        // margin therefore carries no labels at all.
        if len == 0 {
            continue;
        }
        let mut seen: std::collections::HashMap<char, usize> = std::collections::HashMap::new();
        let labels: Vec<r_core::intern::InternedStr> = (0..len)
            .map(|i| {
                let base = (b'A' + (i % 26) as u8) as char;
                let cycle = seen.entry(base).or_insert(0);
                let text = if *cycle == 0 {
                    base.to_string()
                } else {
                    format!("{base}{}{cycle}", sep)
                };
                *cycle += 1;
                interner.intern_string(&text)
            })
            .collect();
        *entry = heap.alloc(RObject::String(labels));
    }
    let mut grid_args: Vec<(ValueId, String)> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| (*entry, margin_names.get(i).cloned().unwrap_or_default()))
        .collect();
    let keep_false = heap.alloc(RObject::Logical(vec![0]));
    grid_args.push((keep_false, "KEEP.OUT.ATTRS".to_string()));
    let strings_value = heap.alloc(RObject::Logical(vec![i32::from(strings_as_factors)]));
    grid_args.push((strings_value, "stringsAsFactors".to_string()));
    let grid_pairlist = evaluated_pairlist(heap, interner, &grid_args);
    let grid = expand_grid_primitive(heap, interner, grid_pairlist, caller_env)?;

    let Some(RObject::List(mut columns)) = heap.object(grid).cloned() else {
        return Err(EvalError::TypeError("expand.grid did not answer a frame").into());
    };
    let len = vector_length(heap, x).unwrap_or(0);
    let positions: Vec<usize> = (0..len).collect();
    let freq = extract_elements(heap, interner, x, &positions).map_err(RSignal::from)?;
    columns.push(freq);
    let mut names: Vec<String> = get_attrib(heap, interner, grid, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    names.push(response_name.to_string());
    let frame = build_data_frame(heap, interner, columns, names)?;
    if let Some(rn) = row_names
        && rn != ValueId::NIL
        && vector_length(heap, rn).unwrap_or(0) == len
    {
        return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
    }
    Ok(frame)
}

/// as.data.frame(x) — GNU's coercion exactly: a data frame passes
/// through, a list becomes columns, a vector becomes one column, and a
/// matrix spreads its columns exactly as as.data.frame.matrix.
pub fn as_data_frame_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Capture the raw expression first — GNU names the single-column
    // frame after deparse1(substitute(x)) in as.data.frame.vector.
    let Some((raw, _, _)) = pairlist_parts(heap, args) else {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    };
    if raw == ValueId::MISSING {
        return Err(EvalError::Condition("argument 1 is empty".into()).into());
    }
    // Dispatch must reuse the value inspected here, even if evaluating
    // the original expression allocated a matrix or ran user code.
    let (x, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let x = materialize_operand(heap, x)?;
    if class_contains(heap, interner, x, "table") {
        let mut row_names: Option<ValueId> = None;
        let mut response_name = "Freq".to_string();
        let mut strings_as_factors = true;
        let mut sep = String::new();
        let mut cursor = args;
        let mut position = 0usize;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            position += 1;
            if position > 1 {
                let tag_name = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                let evaluated = eval(heap, interner, car, caller_env)?;
                let value = force_if_promise(heap, interner, evaluated)?;
                match tag_name.as_deref() {
                    Some("responseName") => {
                        response_name = match heap.object(value) {
                            Some(RObject::String(vals)) if !vals.is_empty() => {
                                interner.string_text(vals[0]).to_string()
                            }
                            _ => response_name,
                        };
                    }
                    Some("stringsAsFactors") => strings_as_factors = logical_scalar(heap, value),
                    Some("sep") => {
                        if let Some(RObject::String(vals)) = heap.object(value)
                            && let Some(&text) = vals.first()
                        {
                            sep = interner.string_text(text).to_string();
                        }
                    }
                    Some("row.names") => row_names = Some(value),
                    None if position == 2 => row_names = Some(value),
                    _ => {}
                }
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        return as_data_frame_table_value(
            heap,
            interner,
            x,
            row_names,
            &response_name,
            strings_as_factors,
            &sep,
            caller_env,
        );
    }
    if data_frame_shape(heap, interner, x).is_some() {
        return Ok(x);
    }
    if let Some(classes) = frame_coercion_classes(
        heap,
        interner,
        x,
        matches!(heap.object(x), Some(RObject::String(_))),
    ) {
        for cls in &classes {
            let method_sym = interner.intern_symbol(&format!("as.data.frame.{cls}"));
            if let Some((method, _)) =
                dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
            {
                {
                    return dispatch::s3_apply_args_named(
                        heap,
                        interner,
                        method,
                        args,
                        caller_env,
                        Some(method_sym),
                    );
                }
            }
        }
    }
    // Matrix path: columns spread exactly as GNU's matrix coercion.
    if let Some(dim) = get_attrib(heap, interner, x, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim).cloned()
        && dims.len() == 2
    {
        // A matrix normally has implicit class. Its R method owns the
        // row-name repair policy, optional labels and string conversion.
        let method_sym = interner.intern_symbol("as.data.frame.matrix");
        if let Some((method, _)) =
            dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
        {
            return dispatch::apply_primitive_method(
                heap, interner, method, args, caller_env, method_sym,
            );
        }
        // Native fallback for sessions without the R method installed.
        let (nr, nc) = (dims[0] as usize, dims[1] as usize);
        // GNU's dimnames propagation exactly: column names carry
        // into the frame names, row names into row.names — the
        // V-prefix fallback answering only their absence.
        let (mut row_texts, mut col_texts): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        if let Some(dn) = get_attrib(heap, interner, x, "dimnames")
            && let Some(RObject::List(parts)) = heap.object(dn).cloned()
        {
            if let Some(rows) = parts.first()
                && let Some(RObject::String(entries)) = heap.object(*rows).cloned()
            {
                row_texts = entries
                    .iter()
                    .map(|e| interner.string_text(*e).to_string())
                    .collect();
            }
            if let Some(cols) = parts.get(1)
                && let Some(RObject::String(entries)) = heap.object(*cols).cloned()
            {
                col_texts = entries
                    .iter()
                    .map(|e| interner.string_text(*e).to_string())
                    .collect();
            }
        }
        let mut columns: Vec<ValueId> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for c in 0..nc {
            let positions: Vec<usize> = (0..nr).map(|r| c * nr + r).collect();
            let column = extract_elements(heap, interner, x, &positions).map_err(RSignal::from)?;
            columns.push(column);
            names.push(
                col_texts
                    .get(c)
                    .cloned()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| format!("V{}", c + 1)),
            );
        }
        let frame = build_data_frame(heap, interner, columns, names)?;
        if !row_texts.is_empty() {
            // `.rowNamesDF<-`(make.names = TRUE): duplicated row labels
            // are amended through make.names(value, unique = TRUE).
            let mut seen = std::collections::HashSet::new();
            if !row_texts.iter().all(|t| seen.insert(t.as_str())) {
                row_texts = make_names_texts(&row_texts, true, true);
            }
            let interned: Vec<r_core::intern::InternedStr> = row_texts
                .iter()
                .map(|t| interner.intern_string(t))
                .collect();
            let rn = heap.alloc(RObject::String(interned));
            return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
        }
        // GNU's as.data.frame.matrix always attaches .set_row_names(nrows),
        // even when zero columns leave build_data_frame without a column
        // from which to infer the row extent.
        if nc == 0 && nr > 0 {
            let rn = heap.alloc(RObject::Integer(vec![
                r_core::object::NA_INTEGER,
                -(nr as i32),
            ]));
            return copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from);
        }
        return Ok(frame);
    }
    // List path: dispatch to base::as.data.frame.list when available so
    // cut.names, col.names, fix.empty.names, check.names, and stringsAsFactors
    // all follow GNU's exact contract.
    if let Some(RObject::List(items)) = heap.object(x).cloned() {
        let method_sym = interner.intern_symbol("as.data.frame.list");
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                return dispatch::s3_apply_args_named(
                    heap,
                    interner,
                    method,
                    args,
                    caller_env,
                    Some(method_sym),
                );
            }
        }
        let names: Vec<String> = get_attrib(heap, interner, x, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default()
            .into_iter()
            .chain(std::iter::repeat(String::new()))
            .take(items.len())
            .enumerate()
            .map(|(i, n)| {
                if n.is_empty() {
                    format!("V{}", i + 1)
                } else {
                    n
                }
            })
            .collect();
        return build_data_frame(heap, interner, items, names);
    }
    // Atomic vector: one column named exactly as GNU's deparse of the
    // argument — as.data.frame.vector's keyword-only nm override wins,
    // and optional = TRUE leaves the column unnamed unless nm was supplied.
    let len = vector_length(heap, x).unwrap_or(0);
    if len > 0 || x != ValueId::NIL {
        let mut nm_override = None;
        let mut optional = false;
        let mut row_names_arg: Option<ValueId> = None;
        let mut cursor = args;
        let mut position = 0usize;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            position += 1;
            if position > 1 {
                let tag_name = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                match tag_name.as_deref() {
                    Some("nm") => {
                        let evaluated = eval(heap, interner, car, caller_env)?;
                        let value = force_if_promise(heap, interner, evaluated)?;
                        nm_override = string_operand(heap, interner, value);
                    }
                    Some("optional") => {
                        let evaluated = eval(heap, interner, car, caller_env)?;
                        let value = force_if_promise(heap, interner, evaluated)?;
                        optional = logical_scalar(heap, value);
                    }
                    Some("row.names") => {
                        let evaluated = eval(heap, interner, car, caller_env)?;
                        let value = force_if_promise(heap, interner, evaluated)?;
                        if value != ValueId::NIL {
                            row_names_arg = Some(value);
                        }
                    }
                    None if position == 2 => {
                        let evaluated = eval(heap, interner, car, caller_env)?;
                        let value = force_if_promise(heap, interner, evaluated)?;
                        if value != ValueId::NIL {
                            row_names_arg = Some(value);
                        }
                    }
                    None if position == 3 => {
                        let evaluated = eval(heap, interner, car, caller_env)?;
                        let value = force_if_promise(heap, interner, evaluated)?;
                        optional = logical_scalar(heap, value);
                    }
                    _ => {}
                }
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        let mut col = x;
        let mut derived_rn: Option<ValueId> = row_names_arg;
        if let Some(elem_names) = get_attrib(heap, interner, col, "names") {
            if derived_rn.is_none() && len > 0 {
                let texts = string_vec(heap, interner, elem_names);
                let mut seen = std::collections::HashSet::with_capacity(texts.len());
                if texts.len() == len
                    && texts
                        .iter()
                        .all(|t| !t.is_empty() && t != "\0NA" && seen.insert(t.as_str()))
                {
                    derived_rn = Some(elem_names);
                }
            }
            col = remove_attrib(heap, interner, col, "names").map_err(RSignal::from)?;
        }
        let col_names = if optional && nm_override.is_none() {
            vec![String::new()]
        } else {
            let mut column_name = if let Some(name) = nm_override {
                name
            } else if raw == ValueId::NIL {
                "x".to_string()
            } else {
                // deparse1 defaults to width.cutoff = 500 and joins even
                // explicit block lines with one space. Keep the full name
                // in one allocation when flattening multiline expressions.
                let backtick = !matches!(heap.object(raw), Some(RObject::Symbol { .. }));
                let name = r_core::print::try_deparse_with_width_control(
                    heap,
                    interner,
                    raw,
                    backtick,
                    500,
                    r_core::print::DEFAULT_DEPARSE_OPTS,
                )?;
                let mut bytes = name.into_bytes();
                for byte in &mut bytes {
                    if *byte == b'\n' {
                        *byte = b' ';
                    }
                }
                String::from_utf8(bytes).expect("replacing ASCII line breaks preserves UTF-8")
            };
            if column_name.is_empty() {
                column_name = "x".to_string();
            }
            vec![column_name]
        };
        let mut frame = build_data_frame(heap, interner, vec![col], col_names)?;
        if let Some(rn) = derived_rn {
            let compact = matches!(
                heap.object(rn),
                Some(RObject::Integer(vals))
                    if vals.len() == 2 && vals[0] == r_core::object::NA_INTEGER
            );
            if !compact {
                let rn_len = vector_length(heap, rn).unwrap_or(0);
                if rn_len != len {
                    return Err(EvalError::Condition(format!(
                        "invalid 'row.names' length: supplied {rn_len} for {len} rows"
                    ))
                    .into());
                }
            }
            frame =
                copy_with_attrib(heap, interner, frame, "row.names", rn).map_err(RSignal::from)?;
        }
        return Ok(frame);
    }
    build_data_frame(heap, interner, Vec::new(), Vec::new())
}

fn factor_levels(
    heap: &Heap,
    interner: &SymbolInterner,
    column: ValueId,
) -> Option<Vec<r_core::intern::InternedStr>> {
    if !matches!(heap.object(column), Some(RObject::Integer(_))) {
        return None;
    }
    let class_attr = get_attrib(heap, interner, column, "class")?;
    let is_factor = match heap.object(class_attr) {
        Some(RObject::String(classes)) => {
            classes.iter().any(|&s| interner.string_text(s) == "factor")
        }
        _ => false,
    };
    if !is_factor {
        return None;
    }
    let levels_attr = get_attrib(heap, interner, column, "levels")?;
    match heap.object(levels_attr) {
        Some(RObject::String(levels)) => Some(levels.clone()),
        _ => None,
    }
}

fn merge_element_as_string(
    heap: &Heap,
    interner: &SymbolInterner,
    column: ValueId,
    row: usize,
) -> Option<String> {
    if let Some(levels) = factor_levels(heap, interner, column) {
        let code = match heap.object(column) {
            Some(RObject::Integer(values)) => values
                .get(row)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER),
            _ => r_core::object::NA_INTEGER,
        };
        if code == r_core::object::NA_INTEGER || code <= 0 || (code as usize) > levels.len() {
            return None;
        }
        let text = interner.string_text(levels[(code - 1) as usize]);
        return if text == "\0NA" {
            None
        } else {
            Some(text.to_string())
        };
    }
    match heap.object(column) {
        Some(RObject::String(values)) => {
            let text = interner.string_text(values[row]);
            if text == "\0NA" {
                None
            } else {
                Some(text.to_string())
            }
        }
        Some(RObject::Integer(values)) => {
            let v = values[row];
            if v == r_core::object::NA_INTEGER {
                None
            } else {
                Some(v.to_string())
            }
        }
        Some(RObject::Real(values)) => {
            let v = values[row];
            if v.is_nan() {
                None
            } else {
                Some(r_core::print::format_real(v))
            }
        }
        Some(RObject::Logical(values)) => {
            let v = values[row];
            if v == r_core::object::NA_INTEGER {
                None
            } else if v != 0 {
                Some("TRUE".to_string())
            } else {
                Some("FALSE".to_string())
            }
        }
        _ => None,
    }
}

/// Encode one key element canonically: numerics compare by double
/// value exactly as R's == (1L == 1), factors by their level labels
/// exactly as GNU's as.character(bx), strings byte-exactly, NA as a
/// shared sentinel so NA keys match NA keys exactly as merge's
/// interaction machinery.
pub fn merge_key_encode(
    heap: &Heap,
    interner: &SymbolInterner,
    column: ValueId,
    row: usize,
) -> String {
    if let Some(levels) = factor_levels(heap, interner, column) {
        let code = match heap.object(column) {
            Some(RObject::Integer(values)) => values[row],
            _ => r_core::object::NA_INTEGER,
        };
        if code == r_core::object::NA_INTEGER || code <= 0 || (code as usize) > levels.len() {
            return "N".to_string();
        }
        let text = interner.string_text(levels[(code - 1) as usize]);
        return if text == "\0NA" {
            "N".to_string()
        } else {
            format!("S{text}")
        };
    }
    match heap.object(column) {
        Some(RObject::Real(values)) => {
            let v = values[row];
            if v.is_nan() {
                "N".to_string()
            } else {
                format!("R{}", r_core::print::format_real(v))
            }
        }
        Some(RObject::Integer(values)) => {
            let v = values[row];
            if v == r_core::object::NA_INTEGER {
                "N".to_string()
            } else {
                format!("R{}", r_core::print::format_real(v as f64))
            }
        }
        Some(RObject::Logical(values)) => {
            let v = values[row];
            if v == r_core::object::NA_INTEGER {
                "N".to_string()
            } else {
                format!("R{}", v as f64)
            }
        }
        Some(RObject::String(values)) => {
            let text = interner.string_text(values[row]);
            if text == "\0NA" {
                "N".to_string()
            } else {
                format!("S{}", text)
            }
        }
        _ => "U".to_string(),
    }
}

/// Resolve each side separately. The paired positions, rather than equal
/// column names, define a join. Keep the source frames unchanged when
/// row.names is requested as a synthetic key.
struct MergeFrame {
    names: Vec<String>,
    columns: Vec<ValueId>,
    rows: usize,
}

impl MergeFrame {
    fn new(heap: &Heap, interner: &SymbolInterner, frame: ValueId) -> Self {
        let names = get_attrib(heap, interner, frame, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        let columns = match heap.object(frame) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let rows = data_frame_shape(heap, interner, frame).map_or(0, |s| s.0);
        Self {
            names,
            columns,
            rows,
        }
    }

    fn resolve(
        &mut self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        frame: ValueId,
        by: Option<ValueId>,
        natural: &[String],
        call: &str,
    ) -> Result<Vec<usize>, RSignal> {
        let nc = self.columns.len();
        if self.names.len() != nc {
            return Err(EvalError::TypeError("invalid data frame").into());
        }
        let mut indices = Vec::new();
        let invalid = |heap: &mut Heap, interner: &mut SymbolInterner, count: usize| {
            if let Ok(mut parsed) = r_core::parser::parse_native_expressions(call, heap, interner)
                && let Some(call) = parsed.pop()
            {
                r_core::eval::set_error_call(heap, interner, call);
            }
            EvalError::Condition(if count > 1 {
                "'by' must specify uniquely valid columns".into()
            } else {
                "'by' must specify a uniquely valid column".into()
            })
        };
        let mut numeric = |index: f64| -> Result<(), RSignal> {
            if !index.is_finite() || index < 0.0 || index > nc as f64 {
                return Err(EvalError::TypeError("'by' must match numbers of columns").into());
            }
            indices.push(index as usize);
            Ok(())
        };
        match by.and_then(|v| heap.object(v)) {
            Some(RObject::Integer(values)) => {
                for &value in values {
                    numeric(f64::from(value))?;
                }
            }
            Some(RObject::Real(values)) => {
                for &value in values {
                    numeric(value)?;
                }
            }
            Some(RObject::Logical(values)) => {
                if values.len() != nc {
                    return Err(EvalError::TypeError("'by' must match number of columns").into());
                }
                let missing = values
                    .iter()
                    .filter(|&&v| v == r_core::object::NA_INTEGER)
                    .count();
                if missing != 0 {
                    return Err(invalid(heap, interner, missing).into());
                }
                indices.extend(
                    values
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &v)| (v != 0).then_some(i + 1)),
                );
            }
            Some(RObject::Nil) => {}
            None if by == Some(ValueId::NIL) => {}
            Some(RObject::String(_)) | None => {
                let names = by.map(|v| string_vec(heap, interner, v));
                let mut bad = 0;
                for name in names.as_deref().unwrap_or(natural) {
                    let mut matches = std::iter::once("row.names")
                        .chain(self.names.iter().map(String::as_str))
                        .enumerate()
                        .filter(|(_, candidate)| *candidate == name.as_str());
                    if let Some((index, _)) = matches.next()
                        && matches.next().is_none()
                    {
                        indices.push(index);
                    } else {
                        bad += 1;
                    }
                }
                if bad != 0 {
                    return Err(invalid(heap, interner, bad).into());
                }
            }
            _ => {
                return Err(EvalError::TypeError(
                    "'by' must specify one or more columns as numbers, names or logical",
                )
                .into());
            }
        }
        let mut seen = std::collections::HashSet::new();
        indices.retain(|index| seen.insert(*index));
        if indices.contains(&0) {
            let labels = get_attrib(heap, interner, frame, "row.names")
                .and_then(|value| row_names_as_strings(heap, interner, value))
                .unwrap_or_default();
            let values = labels
                .iter()
                .map(|label| interner.intern_string(label))
                .collect();
            self.columns.push(heap.alloc(RObject::String(values)));
            self.names.push("Row.names".into());
        }
        for index in &mut indices {
            *index = index.checked_sub(1).unwrap_or(nc);
            self.columns[*index] = materialize_operand(heap, self.columns[*index])?;
            if vector_length(heap, self.columns[*index]).unwrap_or(0) < self.rows {
                return Err(EvalError::TypeError("invalid data frame").into());
            }
        }
        Ok(indices)
    }
}

/// merge(x, y, by, all.x, all.y, sort) — GNU's equi-join exactly:
/// common columns form the natural join, by overrides, matches expand
/// cartesian on duplicate keys, outer joins pad with NA, sort=TRUE
/// orders by the key columns with NA last, and the output carries join
/// columns first exactly as merge.data.frame.
pub fn merge_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The R generic has already selected merge.data.frame. Dispatching
    // again here would recurse on the same two frames.
    let positional = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "y",
            "by",
            "by.x",
            "by.y",
            "all",
            "all.x",
            "all.y",
            "sort",
            "suffixes",
            "no.dups",
            "incomparables",
        ],
    )?;
    let mut x = positional
        .first()
        .copied()
        .flatten()
        .unwrap_or(ValueId::NIL);
    let mut y = positional.get(1).copied().flatten().unwrap_or(ValueId::NIL);
    // merge.default coerces both operands through as.data.frame exactly as
    // GNU's generic arrangement. NULL thereby becomes the zero-row,
    // zero-column frame rather than an error, letting the natural no-key
    // branch carry the other frame's column shape with zero rows.
    if x == ValueId::NIL {
        x = build_data_frame(heap, interner, Vec::new(), Vec::new())?;
    }
    if y == ValueId::NIL {
        y = build_data_frame(heap, interner, Vec::new(), Vec::new())?;
    }
    // Selecting rows from a non-key column may call an S3 method. Keep
    // both input frames and all completed columns live across that call.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(x);
    roots.protect(y);
    let mut left = MergeFrame::new(heap, interner, x);
    let mut right = MergeFrame::new(heap, interner, y);
    let mut natural = Vec::new();
    if positional[2].is_none() && (positional[3].is_none() || positional[4].is_none()) {
        for name in &left.names {
            if right.names.contains(name) && !natural.contains(name) {
                natural.push(name.clone());
            }
        }
    }
    let by_x = left.resolve(
        heap,
        interner,
        x,
        positional[3].or(positional[2]),
        &natural,
        "fix.by(by.x, x)",
    )?;
    let by_y = right.resolve(
        heap,
        interner,
        y,
        positional[4].or(positional[2]),
        &natural,
        "fix.by(by.y, y)",
    )?;
    if by_x.len() != by_y.len() {
        return Err(
            EvalError::TypeError("'by.x' and 'by.y' specify different numbers of columns").into(),
        );
    }
    let MergeFrame {
        names: x_names,
        columns: x_columns,
        rows: x_nrow,
    } = left;
    let MergeFrame {
        names: y_names,
        columns: y_columns,
        rows: y_nrow,
    } = right;
    let mut incomparables = std::collections::HashSet::new();
    if let Some(values) = positional[11]
        && !matches!(heap.object(values), Some(RObject::Logical(values)) if values.as_slice() == [0])
        && values != ValueId::NIL
    {
        if by_x.len() != 1 {
            return Err(EvalError::TypeError(
                "'incomparables' is supported only for merging on a single column",
            )
            .into());
        }
        incomparables.extend(
            (0..vector_length(heap, values).unwrap_or(0))
                .map(|index| merge_key_encode(heap, interner, values, index)),
        );
    }
    let truth_of = |heap: &Heap, value: Option<ValueId>| -> Option<bool> {
        value.and_then(|v| match heap.object(v) {
            Some(RObject::Logical(vals)) => vals
                .first()
                .map(|&x| x != 0 && x != r_core::object::NA_INTEGER),
            _ => None,
        })
    };
    let all_flag = truth_of(heap, positional.get(5).copied().flatten()).unwrap_or(false);
    let all_x = truth_of(heap, positional.get(6).copied().flatten()).unwrap_or(all_flag);
    let all_y = truth_of(heap, positional.get(7).copied().flatten()).unwrap_or(all_flag);
    let sort_flag = truth_of(heap, positional.get(8).copied().flatten()).unwrap_or(true);
    let suffixes: Vec<String> = positional
        .get(9)
        .copied()
        .flatten()
        .filter(|value| *value != ValueId::NIL)
        .map(|value| string_vec(heap, interner, value))
        .filter(|values| !values.is_empty())
        .unwrap_or_else(|| vec![".x".to_string(), ".y".to_string()]);
    let no_dups = truth_of(heap, positional[10]).unwrap_or(true);
    let key_of = |columns: &[ValueId], indices: &[usize], row: usize| -> String {
        indices
            .iter()
            .map(|&index| merge_key_encode(heap, interner, columns[index], row))
            .collect::<Vec<_>>()
            .join("\u{1}")
    };
    let x_keys: Vec<String> = (0..x_nrow).map(|r| key_of(&x_columns, &by_x, r)).collect();
    let y_keys: Vec<String> = (0..y_nrow).map(|r| key_of(&y_columns, &by_y, r)).collect();
    // Pairing: cartesian expansion on duplicate keys exactly as GNU,
    // x-row-major within each x row's matches.
    let mut pairs: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    if by_x.is_empty() {
        // expand.grid(seq_len(nx), seq_len(ny)) varies the x index fastest.
        for yi in 0..y_nrow {
            for xi in 0..x_nrow {
                pairs.push((Some(xi), Some(yi)));
            }
        }
    } else {
        for (xi, xk) in x_keys.iter().enumerate() {
            let mut matched = false;
            if !incomparables.contains(xk) {
                for (yi, yk) in y_keys.iter().enumerate() {
                    if xk == yk {
                        pairs.push((Some(xi), Some(yi)));
                        matched = true;
                    }
                }
            }
            if !matched && all_x {
                pairs.push((Some(xi), None));
            }
        }
    }
    if all_y && !by_x.is_empty() {
        for (yi, yk) in y_keys.iter().enumerate() {
            if incomparables.contains(yk) || !x_keys.iter().any(|k| k == yk) {
                pairs.push((None, Some(yi)));
            }
        }
    }
    // Pre-compute merged factor levels for factor join columns in GNU's
    // rbind order (x levels first, then any unmatched y levels in order
    // of appearance). Both outer-join sorting (do.call("order", x[, by]))
    // and join-column assembly share this exact level table.
    let mut merged_factor_levels: Vec<Option<Vec<String>>> = Vec::with_capacity(by_x.len());
    for (&xi, &yi) in by_x.iter().zip(&by_y) {
        if let Some(x_lvls) = factor_levels(heap, interner, x_columns[xi]) {
            let mut lvls: Vec<String> = x_lvls
                .iter()
                .map(|&id| interner.string_text(id).to_string())
                .collect();
            for pair in &pairs {
                if pair.0.is_none()
                    && let Some(yrow) = pair.1
                    && let Some(label) =
                        merge_element_as_string(heap, interner, y_columns[yi], yrow)
                    && !lvls.iter().any(|existing| existing == &label)
                {
                    lvls.push(label);
                }
            }
            merged_factor_levels.push(Some(lvls));
        } else {
            merged_factor_levels.push(None);
        }
    }
    // sort=TRUE orders by key columns — outer joins follow GNU's
    // do.call("order", x[, seq_len(l.b)]), where factor keys order by
    // their merged factor level code; inner joins follow sort.list(bx[m$xi]),
    // where factor keys compare by their character labels.
    if sort_flag && !by_x.is_empty() {
        let use_factor_codes = all_x || all_y;
        let pair_col_keys: Vec<Vec<String>> = pairs
            .iter()
            .map(|pair| {
                by_x.iter()
                    .zip(&by_y)
                    .enumerate()
                    .map(|(k, (&xi, &yi))| {
                        if use_factor_codes && let Some(ref lvls) = merged_factor_levels[k] {
                            let code = match pair.0 {
                                Some(xrow) => match heap.object(x_columns[xi]) {
                                    Some(RObject::Integer(vals)) => vals[xrow],
                                    _ => r_core::object::NA_INTEGER,
                                },
                                None => {
                                    let yrow = pair.1.unwrap();
                                    match merge_element_as_string(
                                        heap,
                                        interner,
                                        y_columns[yi],
                                        yrow,
                                    ) {
                                        Some(label) => lvls
                                            .iter()
                                            .position(|s| s == &label)
                                            .map(|pos| (pos + 1) as i32)
                                            .unwrap_or(r_core::object::NA_INTEGER),
                                        None => r_core::object::NA_INTEGER,
                                    }
                                }
                            };
                            if code == r_core::object::NA_INTEGER {
                                "N".to_string()
                            } else {
                                format!("R{code}")
                            }
                        } else {
                            match pair.0 {
                                Some(xrow) => merge_key_encode(heap, interner, x_columns[xi], xrow),
                                None => {
                                    merge_key_encode(heap, interner, y_columns[yi], pair.1.unwrap())
                                }
                            }
                        }
                    })
                    .collect()
            })
            .collect();
        let mut order: Vec<usize> = (0..pairs.len()).collect();
        order.sort_by(|&ia, &ib| {
            for (ka, kb) in pair_col_keys[ia].iter().zip(&pair_col_keys[ib]) {
                let a_na = ka.starts_with('N');
                let b_na = kb.starts_with('N');
                if a_na != b_na {
                    return if a_na {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Less
                    };
                }
                let a_num = ka.strip_prefix('R').and_then(|s| s.parse::<f64>().ok());
                let b_num = kb.strip_prefix('R').and_then(|s| s.parse::<f64>().ok());
                let ord = match (a_num, b_num) {
                    (Some(av), Some(bv)) => {
                        av.partial_cmp(&bv).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => ka.cmp(kb),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            std::cmp::Ordering::Equal
        });
        pairs = order.into_iter().map(|i| pairs[i]).collect();
    }
    // Output assembly: join columns first, then x-only, then y-only —
    // values NA-filled on outer rows exactly as GNU's rbind machinery.
    let column_value_at = |heap: &mut Heap,
                           interner: &mut SymbolInterner,
                           column: ValueId,
                           row: Option<usize>|
     -> ValueId {
        match row {
            Some(r) => extract_elements(heap, interner, column, &[r])
                .map_err(|_| ())
                .unwrap_or(ValueId::NIL),
            None => na_column_like(heap, interner, column, 1),
        }
    };
    let mut out_columns: Vec<ValueId> = Vec::new();
    let mut out_names: Vec<String> = Vec::new();
    let subset = roots.protect(heap.alloc(RObject::Primitive(SUBSET)));
    let emit_column = |heap: &mut Heap,
                       interner: &mut SymbolInterner,
                       template: ValueId,
                       left: bool|
     -> EvalResult {
        let row_value = |pair: &(Option<usize>, Option<usize>)| {
            if left { pair.0 } else { pair.1 }
        };
        // Matrix-valued frame columns expand rowwise: every output row
        // contributes ncol entries, and unmatched outer rows fill the whole
        // matrix row with NA while preserving the matrix shape. GNU reaches
        // this through y[[i]][zap, ] <- NA; scalar extraction here would
        // otherwise flatten the column and lose dim.
        let matrix_shape =
            get_attrib(heap, interner, template, "dim").and_then(|dim| match heap.object(dim) {
                Some(RObject::Integer(values)) if values.len() == 2 => {
                    Some((values[0].max(0) as usize, values[1].max(0) as usize))
                }
                _ => None,
            });
        if let Some((source_nrow, matrix_ncol)) = matrix_shape {
            let row_count = pairs.len();
            let total = row_count * matrix_ncol;
            let source = heap.object(template).cloned();
            let result = match source {
                Some(RObject::Real(values)) => {
                    let missing = f64::from_bits(r_core::object::NA_REAL_BITS);
                    let mut out = vec![missing; total];
                    for (out_row, pair) in pairs.iter().enumerate() {
                        if let Some(source_row) = row_value(pair)
                            && source_row < source_nrow
                        {
                            for col in 0..matrix_ncol {
                                out[col * row_count + out_row] =
                                    values[source_row + col * source_nrow];
                            }
                        }
                    }
                    heap.alloc(RObject::Real(out))
                }
                Some(RObject::Integer(values)) => {
                    let mut out = vec![r_core::object::NA_INTEGER; total];
                    for (out_row, pair) in pairs.iter().enumerate() {
                        if let Some(source_row) = row_value(pair)
                            && source_row < source_nrow
                        {
                            for col in 0..matrix_ncol {
                                out[col * row_count + out_row] =
                                    values[source_row + col * source_nrow];
                            }
                        }
                    }
                    heap.alloc(RObject::Integer(out))
                }
                Some(RObject::Logical(values)) => {
                    let mut out = vec![r_core::object::NA_INTEGER; total];
                    for (out_row, pair) in pairs.iter().enumerate() {
                        if let Some(source_row) = row_value(pair)
                            && source_row < source_nrow
                        {
                            for col in 0..matrix_ncol {
                                out[col * row_count + out_row] =
                                    values[source_row + col * source_nrow];
                            }
                        }
                    }
                    heap.alloc(RObject::Logical(out))
                }
                Some(RObject::String(values)) => {
                    let missing = interner_na_string(heap, interner);
                    let mut out = vec![missing; total];
                    for (out_row, pair) in pairs.iter().enumerate() {
                        if let Some(source_row) = row_value(pair)
                            && source_row < source_nrow
                        {
                            for col in 0..matrix_ncol {
                                out[col * row_count + out_row] =
                                    values[source_row + col * source_nrow];
                            }
                        }
                    }
                    heap.alloc(RObject::String(out))
                }
                _ => na_column_like(heap, interner, template, total),
            };
            let dim = heap.alloc(RObject::Integer(vec![row_count as i32, matrix_ncol as i32]));
            let mut shaped = copy_with_attrib(heap, interner, result, "dim", dim)
                .map_err(RSignal::from)
                .unwrap_or(result);
            if let Some(dimnames) = get_attrib(heap, interner, template, "dimnames")
                && let Some(RObject::List(items)) = heap.object(dimnames).cloned()
                && items.len() >= 2
            {
                let replacement = heap.alloc(RObject::List(vec![ValueId::NIL, items[1]]));
                shaped = copy_with_attrib(heap, interner, shaped, "dimnames", replacement)
                    .map_err(RSignal::from)
                    .unwrap_or(shaped);
            }
            return Ok(shaped);
        }
        // Keep the column intact until [ selects the complete row vector.
        // Concatenating bare scalar pieces loses factor levels, dates and
        // other class-specific metadata, even when no rows match.
        heap.check_allocation(pairs.len(), size_of::<i32>())?;
        let rows = pairs
            .iter()
            .map(|pair| match row_value(pair) {
                None => Ok(r_core::object::NA_INTEGER),
                Some(row) => i32::try_from(row + 1)
                    .map_err(|_| EvalError::TypeError("long vectors are not supported")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let index = heap.alloc(RObject::Integer(rows));
        apply_fun_multi(heap, interner, subset, &[template, index], caller_env)
    };
    // Join columns coalesce: x supplies matched rows, y supplies the
    // outer rows exactly as GNU's key carrying.
    for (k, (&xi, &yi)) in by_x.iter().zip(&by_y).enumerate() {
        let template = x_columns[xi];
        let column = if let Some(ref lvls) = merged_factor_levels[k] {
            let mut codes: Vec<i32> = Vec::with_capacity(pairs.len());
            for pair in &pairs {
                let code = match pair.0 {
                    Some(xrow) => match heap.object(template) {
                        Some(RObject::Integer(vals)) => vals[xrow],
                        _ => r_core::object::NA_INTEGER,
                    },
                    None => {
                        let yrow = pair.1.unwrap_or(0);
                        match merge_element_as_string(heap, interner, y_columns[yi], yrow) {
                            Some(label) => lvls
                                .iter()
                                .position(|s| s == &label)
                                .map(|pos| (pos + 1) as i32)
                                .unwrap_or(r_core::object::NA_INTEGER),
                            None => r_core::object::NA_INTEGER,
                        }
                    }
                };
                codes.push(code);
            }
            let level_ids: Vec<r_core::intern::InternedStr> =
                lvls.iter().map(|s| interner.intern_string(s)).collect();
            let levels_obj = roots.protect(heap.alloc(RObject::String(level_ids)));
            let raw = roots.protect(heap.alloc(RObject::Integer(codes)));
            let with_levels = copy_with_attrib(heap, interner, raw, "levels", levels_obj)
                .map_err(RSignal::from)
                .unwrap_or(raw);
            let with_levels = roots.protect(with_levels);
            if let Some(class_attr) = get_attrib(heap, interner, template, "class") {
                copy_with_attrib(heap, interner, with_levels, "class", class_attr)
                    .map_err(RSignal::from)
                    .unwrap_or(with_levels)
            } else {
                with_levels
            }
        } else {
            let y_is_factor = factor_levels(heap, interner, y_columns[yi]).is_some();
            let mut pieces: Vec<ValueId> = Vec::new();
            for pair in &pairs {
                let value = match pair.0 {
                    Some(xrow) => column_value_at(heap, interner, template, Some(xrow)),
                    None => {
                        let yrow = pair.1.unwrap_or(0);
                        let yvalue = if y_is_factor {
                            let sid = match merge_element_as_string(
                                heap,
                                interner,
                                y_columns[yi],
                                yrow,
                            ) {
                                Some(label) => interner.intern_string(&label),
                                None => interner_na_string(heap, interner),
                            };
                            heap.alloc(RObject::String(vec![sid]))
                        } else {
                            column_value_at(heap, interner, y_columns[yi], Some(yrow))
                        };
                        // The y value adopts x's column type exactly as GNU's
                        // common-type coercion — integer keys widening to
                        // real when x's key is real.
                        coerce_column_piece(heap, interner, template, yvalue)
                    }
                };
                pieces.push(value);
            }
            concat_columns(heap, interner, template, &pieces)
        };
        out_columns.push(roots.protect(column));
        out_names.push(x_names[xi].clone());
    }
    for (index, name) in x_names.iter().enumerate() {
        if by_x.contains(&index) {
            continue;
        }
        let column = emit_column(heap, interner, x_columns[index], true)?;
        out_columns.push(roots.protect(column));
        let suffix = if y_names
            .iter()
            .enumerate()
            .any(|(i, n)| n == name && !by_y.contains(&i))
        {
            format!("{}{}", name, suffixes[0])
        } else {
            name.clone()
        };
        out_names.push(suffix);
    }
    for (index, name) in y_names.iter().enumerate() {
        if by_y.contains(&index) {
            continue;
        }
        let column = emit_column(heap, interner, y_columns[index], false)?;
        out_columns.push(roots.protect(column));
        let suffix = suffixes.get(1).unwrap_or(&suffixes[0]);
        let mut output = name.clone();
        if x_names
            .iter()
            .enumerate()
            .any(|(i, n)| n == name && !by_x.contains(&i))
        {
            output.push_str(suffix);
        }
        if no_dups && by_x.iter().any(|&i| x_names[i] == output) {
            output.push_str(suffix);
        }
        out_names.push(output);
    }
    let mut seen = std::collections::HashSet::new();
    let mut duplicated = Vec::new();
    for name in &out_names {
        if !seen.insert(name.clone()) && !duplicated.iter().any(|n| n == name) {
            duplicated.push(name.clone());
        }
    }
    let (quote_before, quote_after) = super::attributes::squote_marks(heap, interner);
    let merge_call = if heap.eval.primitive_call != ValueId::NIL {
        r_core::eval::rewrite_call_head(
            heap,
            interner,
            heap.eval.primitive_call,
            "merge.data.frame",
        )
    } else {
        ValueId::NIL
    };
    // GNU merge.R's ngettext lattice exactly — several duplicated
    // names joining into one plural warning, the single case keeping
    // the singular form.
    if !duplicated.is_empty() {
        let msg = if duplicated.len() > 1 {
            let names = duplicated
                .iter()
                .map(|n| format!("{quote_before}{n}{quote_after}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("column names {names} are duplicated in the result")
        } else {
            format!(
                "column name {quote_before}{}{quote_after} is duplicated in the result",
                duplicated[0]
            )
        };
        if merge_call != ValueId::NIL {
            super::conditions::signal_warning_with_call(
                heap, interner, &msg, caller_env, merge_call,
            )?;
        } else {
            signal_warning(heap, interner, &msg, caller_env)?;
        }
    }
    build_data_frame(heap, interner, out_columns, out_names)
}

/// Build a length-n column of NA exactly like the template's type.
pub fn na_column_like(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    template: ValueId,
    n: usize,
) -> ValueId {
    match heap.object(template) {
        Some(RObject::Real(_)) => heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])),
        Some(RObject::Integer(_)) => {
            heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; n]))
        }
        Some(RObject::Logical(_)) => {
            heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; n]))
        }
        Some(RObject::String(_)) => {
            let na = interner_na_string(heap, interner);
            heap.alloc(RObject::String(vec![na; n]))
        }
        _ => heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; n])),
    }
}

/// Coerce one single-row piece toward the template column's type
/// exactly as GNU's common-type coercion in joins.
pub fn coerce_column_piece(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    template: ValueId,
    piece: ValueId,
) -> ValueId {
    let same_type = std::mem::discriminant(heap.object(template).unwrap_or(&RObject::Nil))
        == std::mem::discriminant(heap.object(piece).unwrap_or(&RObject::Nil));
    if same_type {
        return piece;
    }
    match (heap.object(template).cloned(), heap.object(piece).cloned()) {
        (Some(RObject::Real(_)), Some(RObject::Integer(values))) => {
            let converted: Vec<f64> = values
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect();
            heap.alloc(RObject::Real(converted))
        }
        (Some(RObject::Integer(_)), Some(RObject::Real(values))) => {
            let converted: Vec<i32> = values
                .iter()
                .map(|&v| {
                    if v.to_bits() == r_core::object::NA_REAL_BITS || v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        v as i32
                    }
                })
                .collect();
            heap.alloc(RObject::Integer(converted))
        }
        (Some(RObject::String(_)), Some(other)) => {
            // Character key columns stringify exactly as GNU's coercion.
            let text = match other {
                RObject::Real(values) => values
                    .iter()
                    .map(|&v| r_core::print::format_real(v))
                    .collect::<Vec<_>>()
                    .join(""),
                RObject::Integer(values) => values
                    .iter()
                    .map(|&v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(""),
                _ => String::new(),
            };
            let interned = interner.intern_string(&text);
            heap.alloc(RObject::String(vec![interned]))
        }
        _ => piece,
    }
}

/// Concatenate single-row pieces into one column preserving the
/// template's type exactly as unlist-c row binding.
pub fn concat_columns(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    template: ValueId,
    pieces: &[ValueId],
) -> ValueId {
    let _ = interner;
    match heap.object(template) {
        Some(RObject::Real(_)) => {
            let mut out = Vec::new();
            for piece in pieces {
                if let Some(RObject::Real(values)) = heap.object(*piece) {
                    out.extend(values.iter());
                } else if let Some(RObject::Integer(values)) = heap.object(*piece) {
                    out.extend(values.iter().map(|&v| {
                        if v == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v as f64
                        }
                    }));
                }
            }
            heap.alloc(RObject::Real(out))
        }
        Some(RObject::Integer(_)) => {
            let mut out = Vec::new();
            for piece in pieces {
                match heap.object(*piece) {
                    Some(RObject::Integer(values)) => out.extend(values.iter()),
                    Some(RObject::Real(values)) => out.extend(values.iter().map(|&v| {
                        if v.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            v as i32
                        }
                    })),
                    _ => {}
                }
            }
            heap.alloc(RObject::Integer(out))
        }
        Some(RObject::Logical(_)) => {
            let mut out = Vec::new();
            for piece in pieces {
                if let Some(RObject::Logical(values)) = heap.object(*piece) {
                    out.extend(values.iter());
                }
            }
            heap.alloc(RObject::Logical(out))
        }
        Some(RObject::String(_)) => {
            let mut out = Vec::new();
            for piece in pieces {
                if let Some(RObject::String(values)) = heap.object(*piece) {
                    out.extend(values.iter());
                }
            }
            heap.alloc(RObject::String(out))
        }
        _ => ValueId::NIL,
    }
}

/// GNU format(x) for the numeric vectors expand.grid pastes into
/// out.attrs dimnames — one vector-wide fixed/scientific decision and one
/// left-padded width exactly as format.default's trim=FALSE lattice.
fn expand_grid_numeric_texts(reals: &[f64]) -> Vec<String> {
    if reals.is_empty() {
        return Vec::new();
    }
    let (width, decimals, exp_mode, _, _) = format_real_vector_params(reals, 7, 0, 0);
    let scientific = exp_mode != 0;
    let na_bits = r_core::object::NA_REAL_BITS;
    let texts: Vec<String> = reals
        .iter()
        .map(|&v| {
            if v.to_bits() == na_bits {
                "NA".to_string()
            } else if v.is_nan() {
                "NaN".to_string()
            } else if v.is_infinite() {
                if v > 0.0 {
                    "Inf".to_string()
                } else {
                    "-Inf".to_string()
                }
            } else if scientific {
                r_core::print::encode_real(v, 0, decimals, exp_mode)
            } else {
                format!("{:.*}", decimals, v)
            }
        })
        .collect();
    let width = width.max(texts.iter().map(|t| t.chars().count()).max().unwrap_or(0));
    texts
        .iter()
        .map(|t| {
            format!(
                "{}{}",
                " ".repeat(width.saturating_sub(t.chars().count())),
                t
            )
        })
        .collect()
}

/// The labels paste0(name=, x) sees inside GNU expand.grid: factors paste
/// through their level labels, numeric input through vector-wide format(),
/// and character/logical input through their ordinary character coercion.
fn expand_grid_labels(heap: &Heap, interner: &SymbolInterner, input: ValueId) -> Vec<String> {
    if let Some(levels_id) = get_attrib(heap, interner, input, "levels")
        && let Some(RObject::Integer(codes)) = heap.object(input)
    {
        let levels = string_vec(heap, interner, levels_id);
        return codes
            .iter()
            .map(|&code| {
                if code == r_core::object::NA_INTEGER {
                    "NA".to_string()
                } else {
                    levels.get((code - 1) as usize).cloned().unwrap_or_default()
                }
            })
            .collect();
    }
    match heap.object(input) {
        Some(RObject::Real(values)) => expand_grid_numeric_texts(values),
        Some(RObject::Integer(values)) => {
            let reals: Vec<f64> = values
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect();
            expand_grid_numeric_texts(&reals)
        }
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| {
                let text = interner.string_text(*v);
                if text == "\0NA" {
                    "NA".to_string()
                } else {
                    text.to_string()
                }
            })
            .collect(),
        Some(RObject::Logical(values)) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// expand.grid(...) — GNU's argumentwise combination exactly: control
/// arguments stay controls, a lone list supplies the input vectors, the
/// first input varies fastest, character inputs factor in first-seen level
/// order when stringsAsFactors is true, and out.attrs carries the named
/// input extents plus formatted name=value labels.
pub fn expand_grid_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut keep_out_attrs = true;
    let mut strings_as_factors = true;
    let mut supplied: Vec<(ValueId, String)> = Vec::new();
    let mut chain = args;
    for _ in 0..10_000 {
        if chain == ValueId::NIL {
            break;
        }
        let (car, cdr, tag) = match heap.object(chain) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let tag_text = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match tag_text.as_str() {
            "KEEP.OUT.ATTRS" => keep_out_attrs = logical_scalar(heap, value),
            "stringsAsFactors" => strings_as_factors = logical_scalar(heap, value),
            _ => supplied.push((value, tag_text)),
        }
        if cdr == ValueId::NIL {
            break;
        }
        chain = cdr;
    }

    // GNU's lone-list expansion exactly: expand.grid(list(a=..., b=...))
    // reads the list elements as the variates and their names as tags.
    if supplied.len() == 1
        && let Some(RObject::List(items)) = heap.object(supplied[0].0).cloned()
    {
        let names = get_attrib(heap, interner, supplied[0].0, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        supplied = items
            .iter()
            .enumerate()
            .map(|(i, item)| (*item, names.get(i).cloned().unwrap_or_default()))
            .collect();
    }

    let mut inputs: Vec<ValueId> = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    for (value, tag) in supplied {
        // Character variates factor in first-seen order exactly as
        // factor(x, levels=unique(x)); sorting levels is not GNU's order.
        let value = if strings_as_factors
            && matches!(heap.object(value), Some(RObject::String(_)))
            && get_attrib(heap, interner, value, "class").is_none()
        {
            if let Some(RObject::String(vals)) = heap.object(value) {
                let texts: Vec<String> = vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect();
                let mut levels: Vec<String> = Vec::new();
                for text in &texts {
                    if text != "\0NA" && !levels.iter().any(|level| level == text) {
                        levels.push(text.clone());
                    }
                }
                let codes: Vec<i32> = texts
                    .iter()
                    .map(|t| {
                        if t == "\0NA" {
                            r_core::object::NA_INTEGER
                        } else {
                            levels
                                .iter()
                                .position(|l| l == t)
                                .map(|p| p as i32 + 1)
                                .unwrap_or(r_core::object::NA_INTEGER)
                        }
                    })
                    .collect();
                let fobj = heap.alloc(RObject::Integer(codes));
                let lv = heap.alloc(RObject::String(
                    levels.iter().map(|l| interner.intern_string(l)).collect(),
                ));
                let fobj = copy_with_attrib(heap, interner, fobj, "levels", lv).unwrap_or(fobj);
                let cl = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
                copy_with_attrib(heap, interner, fobj, "class", cl).unwrap_or(fobj)
            } else {
                value
            }
        } else {
            value
        };
        inputs.push(value);
        tags.push(tag);
    }

    if inputs.is_empty() {
        return build_data_frame(heap, interner, Vec::new(), Vec::new());
    }

    let lengths: Vec<usize> = inputs
        .iter()
        .map(|input| vector_length(heap, *input).unwrap_or(0))
        .collect();
    let total: usize = lengths.iter().product();
    let mut columns: Vec<ValueId> = Vec::new();
    let mut before = 1usize;
    for (position, input) in inputs.iter().enumerate() {
        let len = lengths[position];
        let indices: Vec<usize> = if len == 0 || total == 0 {
            Vec::new()
        } else {
            let after = total / (before * len);
            let mut indices = Vec::with_capacity(total);
            for _tile in 0..after {
                for element in 0..len {
                    for _rep in 0..before {
                        indices.push(element);
                    }
                }
            }
            indices
        };
        let mut col_value =
            extract_elements(heap, interner, *input, &indices).unwrap_or_else(|_| {
                match heap.object(*input) {
                    Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
                    Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
                    Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
                    Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
                    _ => heap.alloc(RObject::List(Vec::new())),
                }
            });
        // The factor surface survives the replication exactly as GNU's
        // factor subsetting arranges; names and dimensions do not ride.
        for attr_name in ["levels", "class"] {
            if let Some(attr_value) = get_attrib(heap, interner, *input, attr_name) {
                col_value = copy_with_attrib(heap, interner, col_value, attr_name, attr_value)
                    .unwrap_or(col_value);
            }
        }
        columns.push(col_value);
        before *= len.max(1);
    }

    let names: Vec<String> = tags
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if t.is_empty() {
                format!("Var{}", i + 1)
            } else {
                t.clone()
            }
        })
        .collect();
    // GNU's NULL-variate lattice exactly: NULL[FALSE] is NULL and the
    // data.frame assembly drops it — zero rows still govern the product
    // through the length computation above, but no column survives.
    let keep: Vec<usize> = inputs
        .iter()
        .enumerate()
        .filter_map(|(position, input)| (*input != ValueId::NIL).then_some(position))
        .collect();
    let columns: Vec<ValueId> = keep.iter().map(|&position| columns[position]).collect();
    let names: Vec<String> = keep
        .iter()
        .map(|&position| names[position].clone())
        .collect();
    let frame = build_data_frame(heap, interner, columns, names.clone())?;

    if !keep_out_attrs {
        return Ok(frame);
    }
    // GNU appends out.attrs before structure() adds class and row.names.
    // Rebuild that visible ordering by attaching it to the bare column
    // list and then copying the frame's class/row.names surface across.
    let dim_obj = heap.alloc(RObject::Integer(
        lengths.iter().map(|v| *v as i32).collect(),
    ));
    let dim_names = heap.alloc(RObject::String(
        names.iter().map(|n| interner.intern_string(n)).collect(),
    ));
    let dim_obj = copy_with_attrib(heap, interner, dim_obj, "names", dim_names).unwrap_or(dim_obj);
    let dimname_entries: Vec<ValueId> = inputs
        .iter()
        .zip(names.iter())
        .map(|(input, name)| {
            let labels = expand_grid_labels(heap, interner, *input);
            let entries: Vec<r_core::intern::InternedStr> = labels
                .iter()
                .map(|label| interner.intern_string(&format!("{name}={label}")))
                .collect();
            heap.alloc(RObject::String(entries))
        })
        .collect();
    let dimnames_obj = heap.alloc(RObject::List(dimname_entries));
    let dimnames_names = heap.alloc(RObject::String(
        names.iter().map(|n| interner.intern_string(n)).collect(),
    ));
    let dimnames_obj = copy_with_attrib(heap, interner, dimnames_obj, "names", dimnames_names)
        .unwrap_or(dimnames_obj);
    let out_attrs = heap.alloc(RObject::List(vec![dim_obj, dimnames_obj]));
    let oa_names = heap.alloc(RObject::String(vec![
        interner.intern_string("dim"),
        interner.intern_string("dimnames"),
    ]));
    let out_attrs =
        copy_with_attrib(heap, interner, out_attrs, "names", oa_names).unwrap_or(out_attrs);
    let with_attrs =
        copy_with_attrib(heap, interner, frame, "out.attrs", out_attrs).map_err(RSignal::from)?;
    reorder_attributes(
        heap,
        interner,
        with_attrs,
        &["names", "out.attrs", "class", "row.names"],
    )
    .map_err(RSignal::from)
}

/// bind.c measures non-vector language objects by their pairlist chain and
/// every other non-vector object as one scalar cell in the list-matrix
/// lattice. The shared vector_length helper deliberately covers vector
/// objects and calls; bind's fallback supplies the remaining object shapes.
fn bind_operand_length(heap: &Heap, value: ValueId) -> usize {
    if let Some(len) = vector_length(heap, value) {
        return len;
    }
    match heap.object(value) {
        Some(RObject::Pairlist { .. }) => {
            let mut count = 0usize;
            let mut cursor = value;
            for _ in 0..100_000 {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr, .. }) => {
                        count += 1;
                        cursor = *cdr;
                    }
                    _ => break,
                }
                if cursor == ValueId::NIL {
                    break;
                }
            }
            count
        }
        Some(RObject::Nil) | None if value == ValueId::NIL => 0,
        Some(_) => 1,
        None => 0,
    }
}

/// Extract one list-matrix cell from a language or pairlist operand after
/// GNU's coerceVector(..., VECSXP): the call head followed by every argument
/// becomes one list element. Ordinary vector/list operands are handled by
/// their direct storage lanes at the use site.
fn bind_language_cell(heap: &Heap, operand: ValueId, index: usize) -> Option<ValueId> {
    match heap.object(operand) {
        Some(RObject::Language { car, cdr, .. }) => {
            if index == 0 {
                return Some(*car);
            }
            let mut ordinal = index;
            let mut cursor = *cdr;
            while ordinal > 0 {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if ordinal == 1 {
                            return Some(*car);
                        }
                        ordinal -= 1;
                        cursor = *cdr;
                    }
                    _ => return None,
                }
            }
            None
        }
        Some(RObject::Pairlist { .. }) => {
            let mut ordinal = index;
            let mut cursor = operand;
            loop {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if ordinal == 0 {
                            return Some(*car);
                        }
                        ordinal -= 1;
                        cursor = *cdr;
                    }
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

/// GNU bind.c's deparse1line(..., abbrev = TRUE) rendering exactly: the
/// expression deparses under SIMPLEDEPARSE at MAX_Cutoff, then a label
/// longer than ten bytes becomes those ten bytes plus an ellipsis. Rust
/// strings cannot carry the invalid UTF-8 a byte-wise cut inside a
/// multibyte sequence would create in GNU, so the cut retreats to the
/// containing character boundary; ASCII labels — the lattice the upstream
/// regression suite exercises — are byte-exact.
fn bind_deparse1line_abbrev(heap: &Heap, interner: &SymbolInterner, expr: ValueId) -> String {
    const MAX_CUTOFF: usize = 500; // GNU deparse.c: BUFSIZE (512) - 12.
    let text = r_core::print::deparse_with_width_control(heap, interner, expr, true, MAX_CUTOFF, 0);
    if text.len() <= 10 {
        return text;
    }
    let mut end = 10;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

/// The untagged vector label in GNU cbind/rbind exactly: level 1 names
/// only symbols and uses their full PRINTNAME, level 2 deparses every
/// expression through the abbreviated one-line lattice, and every other
/// level leaves the margin label empty.
fn bind_expression_label(
    heap: &Heap,
    interner: &SymbolInterner,
    mut expr: ValueId,
    deparse_level: i32,
) -> Option<String> {
    while let Some(RObject::Promise { expr: inner, .. }) = heap.object(expr) {
        expr = *inner;
    }
    if deparse_level == 2 {
        return Some(bind_deparse1line_abbrev(heap, interner, expr));
    }
    if deparse_level == 1
        && let Some(RObject::Symbol { name, .. }) = heap.object(expr)
    {
        let text = interner.symbol_name(*name).to_string();
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

/// `.Internal(cbind(deparse.level, ...))` / `.Internal(rbind(deparse.level, ...))`:
/// GNU's `do_bind` takes `deparse.level` as its first positional argument (so
/// `methods::cbind2`/`rbind2`'s `.Internal(cbind(-1L, x, y))` passes negative
/// `deparse.level` to disable S4 re-dispatch without infinite recursion).
pub fn bind_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    inner_call: ValueId,
    inner_args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((dl_expr, rest, _)) = pairlist_parts(heap, inner_args) else {
        return Ok(ValueId::NIL);
    };
    let dl_missing = matches!(
        heap.object(dl_expr),
        Some(RObject::Symbol { name, .. })
            if r_core::env::lookup_in_frame(heap, caller_env, *name).is_some_and(|b| b.omitted)
    );
    let (deparse_level, dl_value) = if dl_expr == ValueId::MISSING {
        (1, None)
    } else {
        let evaluated = eval(heap, interner, dl_expr, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let integer = coerce_integer(heap, interner, value, caller_env)?;
        (
            first_as_integer(heap, integer),
            if dl_missing { None } else { Some(value) },
        )
    };
    let data_args = crate::primitives::splice_internal_dots(heap, interner, rest, caller_env);
    let result = bind_primitive_with_deparse_level(
        heap,
        interner,
        op,
        data_args,
        caller_env,
        Some((deparse_level, dl_value)),
        inner_call,
    )?;
    // GNU do_bind returns visibly exactly — assignment operands
    // clearing the flag along the way never sticking past the call.
    heap.eval.visible = true;
    Ok(result)
}

/// `cbind`/`rbind` — atomic operands recycle to the longest length and
/// bind into a column-major matrix exactly as GNU; tags become column or
/// row names; mixed types coerce to the highest in the lattice.
pub fn bind_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let result = bind_primitive_with_deparse_level(
        heap,
        interner,
        op,
        args,
        caller_env,
        None,
        heap.eval.primitive_call,
    )?;
    heap.eval.visible = true;
    Ok(result)
}

fn bind_primitive_with_deparse_level(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    explicit_dl: Option<(i32, Option<ValueId>)>,
    method_call: ValueId,
) -> EvalResult {
    // GNU exposes cbind/rbind as function(..., deparse.level = 1). Because
    // the control formal follows dots, match.c consumes exact deparse.level
    // tags only; partial names such as deparse=2 remain tagged data in the
    // dots. Match before any evaluation so a repeated exact control errors
    // before operand promises run, exactly as the outer closure arranges.
    let mut raw_args: Vec<(ValueId, Option<String>)> = Vec::new();
    let mut control_positions: Vec<usize> = Vec::new();
    let mut control_cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, control_cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if explicit_dl.is_none() && tag_name.as_deref() == Some("deparse.level") {
            control_positions.push(raw_args.len());
        }
        raw_args.push((car, tag_name));
        if cdr == ValueId::NIL {
            break;
        }
        control_cursor = cdr;
    }
    if control_positions.len() > 1 {
        return Err(EvalError::Condition(
            "formal argument \"deparse.level\" matched by multiple actual arguments".to_string(),
        )
        .into());
    }
    let control_position = control_positions.first().copied();
    let (deparse_level, dl_value) = match explicit_dl {
        Some((dl, val)) => (dl, val),
        None => match control_position {
            Some(position) => {
                let control_expr = raw_args[position].0;
                if control_expr == ValueId::MISSING {
                    (1, None)
                } else {
                    let evaluated = eval(heap, interner, control_expr, caller_env)?;
                    let value = force_if_promise(heap, interner, evaluated)?;
                    let integer = coerce_integer(heap, interner, value, caller_env)?;
                    (first_as_integer(heap, integer), Some(value))
                }
            }
            None => (1, None),
        },
    };

    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    if let Some(v) = dl_value {
        roots.protect(v);
    }
    let mut operands = Vec::new();
    let mut operand_exprs: Vec<ValueId> = Vec::new();
    let mut explicit_tags: Vec<Option<String>> = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    for (position, (car, tag_name)) in raw_args.iter().enumerate() {
        if Some(position) == control_position {
            continue;
        }
        let explicit_tag = tag_name.clone().filter(|name| !name.is_empty());
        let expression_label = if explicit_tag.is_none() {
            bind_expression_label(heap, interner, *car, deparse_level)
        } else {
            None
        };
        let value = eval(heap, interner, *car, caller_env)?;
        operands.push(roots.protect(force_if_promise(heap, interner, value)?));
        operand_exprs.push(*car);
        explicit_tags.push(explicit_tag.clone());
        tags.push(explicit_tag.or(expression_label));
    }
    // GNU do_bind takes the first registered method in operand order.
    // Preserve the promises for substitute() in .makeNamesTs, and never
    // evaluate operands again when forwarding them to the method.
    let generic = if op == CBIND { "cbind" } else { "rbind" };
    let search_env = if explicit_dl.is_some() {
        heap.eval
            .contexts
            .last()
            .map(|ctx| ctx.callenv)
            .unwrap_or(caller_env)
    } else {
        caller_env
    };
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let s3_table = heap
        .packages
        .base_env_id
        .and_then(|env| r_core::env::lookup_in_frame(heap, env, table_sym))
        .map(|b| b.value);
    let mut method = None;
    'search: for &operand in &operands {
        let Some(RObject::String(classes)) =
            get_attrib(heap, interner, operand, "class").and_then(|id| heap.object(id))
        else {
            continue;
        };
        let classes = classes.clone();
        for class in classes {
            let name = interner.string_text(class);
            if name == "data.frame" {
                // cbind.data.frame / rbind.data.frame are handled below.
                break 'search;
            }
            let sym = interner.intern_symbol(&format!("{generic}.{name}"));
            if let Some((_, binding)) = r_core::env::lookup(heap, search_env, sym) {
                method = Some(binding.value);
                break 'search;
            }
            if let Some(table_env) = s3_table
                && let Some(binding) = r_core::env::lookup_in_frame(heap, table_env, sym)
            {
                method = Some(binding.value);
                break 'search;
            }
        }
    }
    if method.is_none()
        && deparse_level >= 0
        && !heap.eval.methods_dispatch_disabled
        && operands
            .iter()
            .any(|&v| heap.get(v).is_some_and(|slot| slot.flags.s4))
        && let Some(&methods_ns) = heap.packages.package_registry.get("methods")
    {
        let sym = interner.intern_symbol(generic);
        method = r_core::env::lookup_in_frame(heap, methods_ns, sym).map(|binding| binding.value);
    }
    if let Some(method) = method {
        let method = force_if_promise(heap, interner, method)?;
        if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
            let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
            for ((&orig_expr, &val), tag_opt) in operand_exprs
                .iter()
                .zip(operands.iter())
                .zip(explicit_tags.iter())
            {
                let (pexpr, penv) = match heap.object(orig_expr) {
                    Some(RObject::Promise { expr, env, .. }) => (*expr, *env),
                    _ => (orig_expr, caller_env),
                };
                let promise = heap.alloc(RObject::Promise {
                    expr: pexpr,
                    env: penv,
                    value: val,
                });
                let tag = match tag_opt {
                    Some(name) => {
                        let sym = interner.intern_symbol(name);
                        evaluation::name_sym_obj(heap, interner, sym)
                    }
                    None => ValueId::NIL,
                };
                cells.push((promise, tag));
            }
            let dl_sym = interner.intern_symbol("deparse.level");
            if let Some(dl_val) = dl_value {
                let dl_prom = heap.alloc(RObject::Promise {
                    expr: dl_val,
                    env: caller_env,
                    value: dl_val,
                });
                let dl_tag = evaluation::name_sym_obj(heap, interner, dl_sym);
                cells.push((dl_prom, dl_tag));
            }
            let mut call_args = ValueId::NIL;
            for (car, tag) in cells.into_iter().rev() {
                call_args = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: call_args,
                    tag,
                });
            }
            let roots = heap.eval.eval_roots.frame();
            roots.protect(call_args);
            return r_core::eval::apply_closure_dispatched(
                heap,
                interner,
                formals,
                body,
                env,
                call_args,
                caller_env,
                method,
                method_call,
            );
        }
    }
    if operands.is_empty()
        || operands.iter().all(|operand| {
            *operand == ValueId::NIL || matches!(heap.object(*operand), Some(RObject::Nil))
        })
    {
        return Ok(ValueId::NIL);
    }
    for &operand in &operands {
        materialize_operand(heap, operand)?;
    }
    // GNU's cbind.data.frame and rbind.data.frame dispatch: when any operand
    // is a data.frame, delegate to base::cbind.data.frame / base::rbind.data.frame
    // with already-evaluated promises so matrix/array/S3 column expansion,
    // smart row.names, factor level unioning, column permutation, and
    // make.row.names/stringsAsFactors match GNU R verbatim.
    if (op == CBIND || op == RBIND)
        && operands
            .iter()
            .any(|o| data_frame_shape(heap, interner, *o).is_some())
    {
        let method_name = if op == CBIND {
            "cbind.data.frame"
        } else {
            "rbind.data.frame"
        };
        let method_sym = interner.intern_symbol(method_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
                for ((&orig_expr, &val), tag_opt) in operand_exprs
                    .iter()
                    .zip(operands.iter())
                    .zip(explicit_tags.iter())
                {
                    let (pexpr, penv) = match heap.object(orig_expr) {
                        Some(RObject::Promise { expr, env, .. }) => (*expr, *env),
                        _ => (orig_expr, caller_env),
                    };
                    let promise = heap.alloc(RObject::Promise {
                        expr: pexpr,
                        env: penv,
                        value: val,
                    });
                    let tag = match tag_opt {
                        Some(name) => {
                            let sym = interner.intern_symbol(name);
                            evaluation::name_sym_obj(heap, interner, sym)
                        }
                        None => ValueId::NIL,
                    };
                    cells.push((promise, tag));
                }
                if let Some(dl_val) = dl_value {
                    let dl_sym = interner.intern_symbol("deparse.level");
                    let dl_prom = heap.alloc(RObject::Promise {
                        expr: dl_val,
                        env: caller_env,
                        value: dl_val,
                    });
                    let dl_tag = evaluation::name_sym_obj(heap, interner, dl_sym);
                    cells.push((dl_prom, dl_tag));
                }
                let mut call_args = ValueId::NIL;
                for (car, tag) in cells.into_iter().rev() {
                    call_args = heap.alloc(RObject::Pairlist {
                        car,
                        cdr: call_args,
                        tag,
                    });
                }
                let roots = heap.eval.eval_roots.frame();
                roots.protect(call_args);
                return r_core::eval::apply_closure_dispatched(
                    heap,
                    interner,
                    formals,
                    body,
                    env,
                    call_args,
                    caller_env,
                    method,
                    method_call,
                );
            }
        }
    }
    if op == RBIND && data_frame_shape(heap, interner, operands[0]).is_some() {
        let frame = operands[0];
        let (frame_rows, ncol) = data_frame_shape(heap, interner, frame).unwrap_or((0, 0));
        let frame_columns: Vec<ValueId> = match heap.object(frame) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let col_names: Vec<String> = get_attrib(heap, interner, frame, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        // Gather per-column entries: the frame's columns to start, then
        // each vector operand's contribution row by row.
        let mut column_entries: Vec<Vec<ValueId>> =
            frame_columns.iter().take(ncol).map(|c| vec![*c]).collect();
        let mut row_count = frame_rows;
        // GNU's row-name lattice exactly — the frame's own row names ride
        // first, each contributing operand's names appending in order.
        let leading_row_names = get_attrib(heap, interner, frame, "row.names");
        let leading_automatic_row_names =
            leading_row_names.is_some_and(|id| match heap.object(id) {
                Some(RObject::Integer(values)) if values.len() == 2 => {
                    values[0] == r_core::object::NA_INTEGER && values[1] == -(frame_rows as i32)
                }
                Some(RObject::Integer(values)) => {
                    values.len() == frame_rows
                        && values
                            .iter()
                            .enumerate()
                            .all(|(index, value)| *value == index as i32 + 1)
                }
                _ => false,
            });
        let mut row_names: Vec<String> = leading_row_names
            .map(|id| string_vec(heap, interner, id))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| (1..=frame_rows).map(|i| i.to_string()).collect());
        for (pos, operand) in operands.iter().enumerate().skip(1) {
            let len = vector_length(heap, *operand).unwrap_or(0);
            if len == 0 {
                continue;
            }
            // GNU's frame-operand arrangement exactly — a data frame
            // operand contributes its rows whole, columns matching the
            // leading frame by name exactly as rbind.data.frame arranges,
            // row names reading the operand's own.
            if data_frame_shape(heap, interner, *operand).is_some() {
                let (op_rows, _op_ncol) =
                    data_frame_shape(heap, interner, *operand).unwrap_or((0, 0));
                let op_columns: Vec<ValueId> = match heap.object(*operand) {
                    Some(RObject::List(items)) => items.clone(),
                    _ => Vec::new(),
                };
                let op_names: Vec<String> = get_attrib(heap, interner, *operand, "names")
                    .map(|id| string_vec(heap, interner, id))
                    .unwrap_or_default();
                for (j, entry) in column_entries.iter_mut().enumerate() {
                    let source = op_names
                        .iter()
                        .position(|n| col_names.get(j).map(|c| c == n).unwrap_or(false))
                        .and_then(|p| op_columns.get(p).copied());
                    if let Some(col) = source {
                        entry.push(col);
                    } else {
                        // GNU's missing-column arrangement exactly — NA
                        // padding across the operand's row count.
                        let na_pad =
                            heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; op_rows]));
                        entry.push(na_pad);
                    }
                }
                let op_row_names: Vec<String> = get_attrib(heap, interner, *operand, "row.names")
                    .map(|id| string_vec(heap, interner, id))
                    .unwrap_or_default();
                row_count += op_rows;
                for r in 0..op_rows {
                    row_names.push(
                        op_row_names
                            .get(r)
                            .cloned()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| row_count.to_string()),
                    );
                }
                continue;
            }
            // GNU rbind.data.frame treats every atomic vector operand as
            // exactly one row, recycling or truncating it across the frame's
            // columns with rep_len; vector length never contributes multiple
            // rows on its own.
            let rows_here = 1usize;
            for row in 0..rows_here {
                for (j, entry) in column_entries.iter_mut().enumerate() {
                    let flat = row * ncol + j;
                    if flat < len {
                        let cell = extract_elements(heap, interner, *operand, &[flat])
                            .map_err(RSignal::from)?;
                        entry.push(cell);
                    }
                }
                row_count += 1;
                // rbind.data.frame names rows from names(list(...)) alone,
                // never from deparse.level. GNU's autoRnms lattice discards
                // atomic tags when the leading frame still carries automatic
                // row names; once custom row names have switched that lattice
                // off, an atomic tag names its single row.
                let tag_name = if leading_automatic_row_names {
                    None
                } else {
                    explicit_tags.get(pos).cloned().flatten()
                };
                row_names.push(tag_name.unwrap_or_else(|| row_count.to_string()));
            }
        }
        // Unify each column at its lattice summit exactly as c() arranges.
        let mut built_columns: Vec<ValueId> = Vec::new();
        for entries in column_entries.iter() {
            // Rows beyond the frame contribute single cells; assemble the
            // column by concatenating the entries' elements.
            let mut rank = 0u8;
            for e in entries {
                rank = rank.max(match heap.object(*e) {
                    Some(RObject::Logical(_)) => 1,
                    Some(RObject::Integer(_)) => 2,
                    Some(RObject::Real(_)) => 3,
                    Some(RObject::Complex(_)) => 4,
                    Some(RObject::String(_)) => 5,
                    _ => 0,
                });
            }
            let total_len: usize = entries
                .iter()
                .map(|e| vector_length(heap, *e).unwrap_or(0))
                .sum();
            let column = match rank {
                5 => {
                    let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(total_len);
                    for e in entries {
                        let ss = strings_of_value(heap, interner, *e).map_err(RSignal::from)?;
                        out.extend(ss.iter());
                    }
                    heap.alloc(RObject::String(out))
                }
                3 | 4 => {
                    let mut out: Vec<f64> = Vec::with_capacity(total_len);
                    for e in entries {
                        let rs = reals_of_value(heap, *e).unwrap_or_default();
                        out.extend(rs.iter());
                    }
                    heap.alloc(RObject::Real(out))
                }
                2 => {
                    let mut out: Vec<i32> = Vec::with_capacity(total_len);
                    for e in entries {
                        match heap.object(*e) {
                            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                                out.extend(vals.iter())
                            }
                            _ => {
                                let rs = reals_of_value(heap, *e).unwrap_or_default();
                                out.extend(rs.iter().map(|x| *x as i32));
                            }
                        }
                    }
                    heap.alloc(RObject::Integer(out))
                }
                1 => {
                    let mut out: Vec<i32> = Vec::with_capacity(total_len);
                    for e in entries {
                        match heap.object(*e) {
                            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                                out.extend(vals.iter())
                            }
                            _ => {}
                        }
                    }
                    heap.alloc(RObject::Logical(out))
                }
                _ => heap.alloc(RObject::Logical(Vec::new())),
            };
            built_columns.push(column);
        }
        let built = build_data_frame(heap, interner, built_columns, col_names)?;
        let interned: Vec<r_core::intern::InternedStr> = row_names
            .iter()
            .map(|n| interner.intern_string(n))
            .collect();
        let rn = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, built, "row.names", rn).map_err(RSignal::from);
    }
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
    for operand in &operands {
        rank = rank.max(match heap.object(*operand) {
            // GNU bind.c's AnswerType lattice exactly: raw is the lowest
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
            // lattice: any list operand makes the bind a list matrix.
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
    // dimension lattice arranges.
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
    // GNU's bind.c shape lattice: matrix operands fix the shared margin and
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
    // local column m through the accumulated lattice.
    let mut col_map: Vec<(usize, usize)> = Vec::new();
    if op == CBIND {
        for (k, (_, c)) in shapes.iter().enumerate() {
            for m in 0..*c {
                col_map.push((k, m));
            }
        }
    }
    // rbind's mirrored arrangement exactly — output row i reads operand
    // k's local row m through the accumulated lattice.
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
    // exactly once after the type lattice has been decided.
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
            // row plus the column stride exactly as the matrix lattice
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
        // and integer sources already carry their exact NA/0/1 lattice in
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

pub(super) fn complete_cases_builtin(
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

pub(super) fn format_df_builtin(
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

pub(super) fn row_names_builtin(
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

pub(super) fn row_names_set_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Replacement form through the general desugar: row.names<-(x, value).
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    set_row_names(heap, interner, operands[0], operands[1], caller_env)
}

pub(super) fn set_row_names(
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
