use super::*;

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
/// representation and never participate in data.frame's row-name inheritance.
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
pub(super) fn row_names_as_strings(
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
pub(super) fn frame_coercion_classes(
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
                    let adf_sym = interner.intern_symbol("as.data.frame");
                    let adf_fn = heap
                        .packages
                        .base_namespace_id
                        .or(heap.packages.base_env_id)
                        .and_then(|base| r_core::env::lookup_in_frame(heap, base, adf_sym))
                        .map(|b| b.value);
                    let coerced = if let Some(adf_fn) = adf_fn {
                        let call = heap.alloc(RObject::Language {
                            car: adf_fn,
                            cdr: arg_node,
                            tag: ValueId::NIL,
                        });
                        eval(heap, interner, call, caller_env)?
                    } else {
                        dispatch::s3_apply_args_named(
                            heap,
                            interner,
                            method,
                            arg_node,
                            caller_env,
                            Some(method_sym),
                        )?
                    };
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
                                // GNU's list-expansion rule exactly —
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
            // GNU's NULL-column rule exactly: NULL coerces through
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
    // GNU's fix.empty.names/check.names logic exactly: empty flattened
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
    // positions so both the consistency check and the error text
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
    // GNU exactly — explicit row.names of matching length replaces the
    // automatic sequence, compacting integer 1:n (n > 2) to c(NA, n).
    if let Some(rn) = row_names_arg {
        let frame_nrows = data_frame_shape(heap, interner, frame).map_or(0, |(n, _)| n);
        if vector_length(heap, rn).unwrap_or(0) == frame_nrows {
            let labels = empty_frame_labels(heap, interner, rn)?;
            return copy_with_attrib(heap, interner, frame, "row.names", labels)
                .map_err(RSignal::from);
        }
    }
    Ok(frame)
}

pub(in crate::primitives) fn data_frame_column_rows(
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
