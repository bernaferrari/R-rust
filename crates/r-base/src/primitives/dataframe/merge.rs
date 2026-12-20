use super::construct::row_names_as_strings;
use super::*;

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

type RowPair = (Option<usize>, Option<usize>);

// Index the right side once. Append each bucket in input order so duplicate
// expansion and sort=FALSE retain their original order, even for outer joins.
fn match_rows<K: Eq + std::hash::Hash>(
    heap: &Heap,
    left: &[K],
    right: &[K],
    excluded: &std::collections::HashSet<K>,
    all_x: bool,
    all_y: bool,
) -> Result<Vec<RowPair>, EvalError> {
    let mut index = std::collections::HashMap::<&K, Vec<usize>>::new();
    for (i, key) in right.iter().enumerate() {
        if !excluded.contains(key) {
            index.entry(key).or_default().push(i);
        }
    }
    let mut pairs = Vec::new();
    let mut seen = vec![false; if all_y { right.len() } else { 0 }];
    for (i, key) in left.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        if let Some(rows) = index.get(key) {
            heap.check_allocation(pairs.len().saturating_add(rows.len()), size_of::<RowPair>())?;
            for &j in rows {
                pairs.push((Some(i), Some(j)));
                if all_y {
                    seen[j] = true;
                }
            }
        } else if all_x {
            pairs.push((Some(i), None));
        }
    }
    for (j, matched) in seen.into_iter().enumerate() {
        if !matched {
            pairs.push((None, Some(j)));
        }
    }
    Ok(pairs)
}

// Numeric equality is exact. Converting to display strings for matching
// would collapse adjacent doubles. Normalize signed zeros before hashing.
fn numeric_keys(heap: &Heap, id: ValueId, rows: usize) -> Option<Vec<u64>> {
    let slot = heap.get(id)?;
    if slot.attrib != ValueId::NIL || slot.flags.s4() {
        return None;
    }
    match &slot.body {
        RObject::Real(v) if v.len() == rows && !v.iter().any(|x| x.is_nan()) => Some(
            v.iter()
                .map(|&x| if x == 0. { 0 } else { x.to_bits() })
                .collect(),
        ),
        RObject::Integer(v) if v.len() == rows && !v.contains(&r_core::object::NA_INTEGER) => {
            Some(v.iter().map(|&x| f64::from(x).to_bits()).collect())
        }
        _ => None,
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
    let numeric = if by_x.len() == 1 && incomparables.is_empty() {
        numeric_keys(heap, x_columns[by_x[0]], x_nrow).zip(numeric_keys(
            heap,
            y_columns[by_y[0]],
            y_nrow,
        ))
    } else {
        None
    };
    let numeric_join = numeric.is_some();
    let mut pairs = if by_x.is_empty() {
        // expand.grid(seq_len(nx), seq_len(ny)) varies the x index fastest.
        heap.check_allocation(x_nrow.saturating_mul(y_nrow), size_of::<RowPair>())?;
        let mut pairs = Vec::with_capacity(x_nrow * y_nrow);
        for yi in 0..y_nrow {
            for xi in 0..x_nrow {
                pairs.push((Some(xi), Some(yi)));
            }
        }
        pairs
    } else if let Some((left, right)) = numeric {
        let mut pairs = match_rows(heap, &left, &right, &Default::default(), all_x, all_y)?;
        if sort_flag {
            let key = |pair: &RowPair| {
                f64::from_bits(match *pair {
                    (Some(i), _) => left[i],
                    (_, Some(j)) => right[j],
                    _ => unreachable!("join rows have at least one source"),
                })
            };
            pairs.sort_by(|a, b| key(a).total_cmp(&key(b)));
        }
        pairs
    } else {
        let keys = |columns: &[ValueId], indices: &[usize], rows| {
            (0..rows)
                .map(|row| {
                    indices
                        .iter()
                        .map(|&index| merge_key_encode(heap, interner, columns[index], row))
                        .collect::<Vec<_>>()
                        .join("\u{1}")
                })
                .collect::<Vec<_>>()
        };
        let left = keys(&x_columns, &by_x, x_nrow);
        let right = keys(&y_columns, &by_y, y_nrow);
        match_rows(heap, &left, &right, &incomparables, all_x, all_y)?
    };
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
    if sort_flag && !by_x.is_empty() && !numeric_join {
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
                                    let Some(yrow) = pair.1 else {
                                        return "N".to_string();
                                    };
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
                                None => match pair.1 {
                                    Some(yrow) => {
                                        merge_key_encode(heap, interner, y_columns[yi], yrow)
                                    }
                                    None => "N".to_string(),
                                },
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
        let column = if numeric_join && !all_y {
            let positions: Vec<_> = pairs.iter().filter_map(|pair| pair.0).collect();
            extract_elements(heap, interner, template, &positions)?
        } else if let Some(ref lvls) = merged_factor_levels[k] {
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
    let (quote_before, quote_after) = attributes::squote_marks(heap, interner);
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
    // GNU merge.R's ngettext wording exactly — several duplicated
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
            conditions::signal_warning_with_call(heap, interner, &msg, caller_env, merge_call)?;
        } else {
            signal_warning(heap, interner, &msg, caller_env)?;
        }
    }
    build_data_frame(heap, interner, out_columns, out_names)
}
