use super::construct::frame_coercion_classes;
use super::*;

/// as.data.frame.table's GNU behavior: expand the table dimnames in margin
/// order (the first margin fastest), append the column-major frequencies
/// under responseName, and let character margins factor exactly as
/// expand.grid's stringsAsFactors control arranges.
struct TableFrameOptions<'a> {
    row_names: Option<ValueId>,
    response_name: &'a str,
    strings_as_factors: bool,
    sep: &'a str,
}

fn as_data_frame_table_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    options: TableFrameOptions<'_>,
    caller_env: ValueId,
) -> EvalResult {
    let TableFrameOptions {
        row_names,
        response_name,
        strings_as_factors,
        sep,
    } = options;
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
        // GNU's provideDimnames + dimnames<- behavior exactly: the empty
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
            TableFrameOptions {
                row_names,
                response_name: &response_name,
                strings_as_factors,
                sep: &sep,
            },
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
    // 1D and 3D+ array paths: dispatch to base::as.data.frame.array so
    // interaction dimnames and 1D column naming match GNU exactly.
    if let Some(dim) = get_attrib(heap, interner, x, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim).cloned()
        && (dims.len() == 1 || dims.len() >= 3)
    {
        let method_sym = interner.intern_symbol("as.data.frame.array");
        if let Some((method, _)) =
            dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
        {
            return dispatch::apply_primitive_method(
                heap, interner, method, args, caller_env, method_sym,
            );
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
                String::from_utf8(bytes)
                    .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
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
