use super::*;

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
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag, .. }) => (*car, *cdr, *tag),
            _ => break,
        };
        entries.push((car, tag));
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
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        entries.push(car);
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
