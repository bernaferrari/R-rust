//! Cross-tabulation and frequency table primitives (`xtabs`, `tabulate`, `prop.table`).

use super::super::*;

/// `xtabs(formula)` — tabulate counts over the formula's terms. The
/// one-sided formula's terms evaluate in the calling environment, counts
/// tabulate per sorted-unique level combination column-major exactly as
/// table semantics, and the result carries the xtabs/table class pair
/// with dimnames named by the deparsed term text exactly as GNU.
pub fn xtabs_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut formula = ValueId::NIL;
    let mut data = ValueId::NIL;
    let mut drop_unused = false;
    let mut na_rm = false;
    let mut na_action_name: Option<String> = None;
    let mut add_na = false;
    let mut exclude_arg: Option<ValueId> = None;
    {
        let mut cursor = args;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            let (car, tag, next) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            {
                // Recognize `na.action` by its unevaluated symbol name,
                // matching how model.frame dispatches on the handler.
                let raw_tag = if tag == ValueId::NIL {
                    None
                } else {
                    match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    }
                };
                if raw_tag.as_deref() == Some("na.action")
                    && let Some(RObject::Symbol { name, .. }) = heap.object(car)
                {
                    na_action_name = Some(interner.symbol_name(*name).to_string());
                }
            }
            let value = eval(heap, interner, car, caller_env)?;
            {
                let tag_probe = if tag == ValueId::NIL {
                    None
                } else {
                    match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    }
                };
                match tag_probe.as_deref() {
                    Some("drop.unused.levels") => drop_unused = logical_scalar(heap, value),
                    Some("na.rm") => na_rm = logical_scalar(heap, value),
                    Some("addNA") => add_na = logical_scalar(heap, value),
                    Some("exclude") => exclude_arg = Some(value),
                    _ => {}
                }
            }
            let tag_name = if tag == ValueId::NIL {
                None
            } else {
                match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                }
            };
            match tag_name.as_deref() {
                Some("data") => data = value,
                None => {
                    // GNU's positional arrangement exactly — the first
                    // positional operand is the formula, the second the
                    // data frame exactly as xtabs' signature arranges.
                    if formula == ValueId::NIL {
                        formula = value;
                    } else if data == ValueId::NIL {
                        data = value;
                    }
                }
                _ => {
                    if formula == ValueId::NIL {
                        formula = value;
                    }
                }
            }
            cursor = next;
        }
    }
    // The formula's right-hand side: the second element of the tilde call
    // for one-sided form; terms split across the plus chain exactly as
    // GNU's terms.object decomposition.
    // GNU's two-sided arrangement exactly — the LHS carries the weight
    // column, the right-hand side the binning terms exactly as xtabs'
    // model frame arranges.
    let mut lhs = ValueId::NIL;
    let rhs = match heap.object(formula) {
        Some(RObject::Language { cdr, .. }) => match heap.object(*cdr) {
            Some(RObject::Pairlist { car, cdr: rest, .. }) => {
                if *rest != ValueId::NIL
                    && let Some(RObject::Pairlist { car: second, .. }) = heap.object(*rest)
                {
                    lhs = *car;
                    *second
                } else {
                    *car
                }
            }
            _ => return Err(EvalError::TypeError("xtabs requires a formula").into()),
        },
        _ => return Err(EvalError::TypeError("xtabs requires a formula").into()),
    };
    // Split the plus chain into terms.
    let mut terms: Vec<ValueId> = Vec::new();
    let mut stack = vec![rhs];
    while let Some(term) = stack.pop() {
        let is_plus = match heap.object(term) {
            Some(RObject::Language { car, .. }) => match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "+",
                _ => false,
            },
            _ => false,
        };
        if is_plus {
            if let Some(RObject::Language { cdr, .. }) = heap.object(term) {
                let mut parts = Vec::new();
                let mut cursor = *cdr;
                let mut seen = std::collections::HashSet::new();
                while cursor != ValueId::NIL && seen.insert(cursor) {
                    if let Some(RObject::Pairlist { car, cdr: next, .. }) = heap.object(cursor) {
                        parts.push((*car, *next));
                        cursor = *next;
                    } else {
                        break;
                    }
                }
                if parts.len() == 2 {
                    stack.push(parts[1].0);
                    stack.push(parts[0].0);
                    continue;
                }
            }
            terms.push(term);
        } else {
            terms.push(term);
        }
    }
    // Expand a `.` term across all data columns except the LHS weight
    // column, preserving frame order.
    let mut expanded_terms: Vec<ValueId> = Vec::new();
    let mut dot_names: Vec<Option<String>> = Vec::new();
    for term in &terms {
        let is_dot = matches!(
            heap.object(*term),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "."
        );
        if is_dot && data != ValueId::NIL {
            let cols = match heap.object(data) {
                Some(RObject::List(items)) => Some(items.clone()),
                _ => None,
            };
            if let Some(items) = cols
                && let Some(names_id) = get_attrib(heap, interner, data, "names")
                && let Some(RObject::String(names)) = heap.object(names_id).cloned()
            {
                let lhs_name = match heap.object(lhs) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    _ => String::new(),
                };
                for (i, nm) in names.iter().enumerate() {
                    let text = interner.string_text(*nm).to_string();
                    if text != lhs_name && i < items.len() {
                        expanded_terms.push(items[i]);
                        dot_names.push(Some(text));
                    }
                }
                continue;
            }
        }
        expanded_terms.push(*term);
        dot_names.push(None);
    }
    // Evaluate each term in the caller environment; tabulate combinations.
    let mut columns: Vec<Vec<String>> = Vec::new();
    let mut term_names: Vec<String> = Vec::new();
    let mut factor_levels: Vec<Option<Vec<String>>> = Vec::new();
    for term in &expanded_terms {
        let value = if data != ValueId::NIL {
            let column = match heap.object(*term) {
                Some(RObject::Symbol { name, .. }) => {
                    let want = interner.symbol_name(*name).to_string();
                    // data frames are lists with a names attribute; find
                    // the column positionally exactly as GNU's model frame.
                    let cols = match heap.object(data) {
                        Some(RObject::List(items)) => Some(items.clone()),
                        _ => None,
                    };
                    let mut found = ValueId::NIL;
                    if let Some(items) = cols
                        && let Some(names_id) = get_attrib(heap, interner, data, "names")
                        && let Some(RObject::String(names)) = heap.object(names_id)
                    {
                        for (i, nm) in names.iter().enumerate() {
                            if interner.string_text(*nm) == want && i < items.len() {
                                found = items[i];
                                break;
                            }
                        }
                    }
                    found
                }
                _ => ValueId::NIL,
            };
            if column != ValueId::NIL {
                column
            } else {
                eval(heap, interner, *term, caller_env)?
            }
        } else {
            eval(heap, interner, *term, caller_env)?
        };
        // GNU's factor arrangement exactly — integer codes resolve through
        // the level labels, the full level ladder binning in level order
        // exactly as the model frame carries it.
        let column_levels: Option<Vec<String>> = if is_factor(heap, interner, value) {
            get_attrib(heap, interner, value, "levels").map(|l| string_vec(heap, interner, l))
        } else {
            None
        };
        let texts: Vec<String> = match (heap.object(value), &column_levels) {
            (Some(RObject::Integer(vals)), Some(ladder)) => vals
                .iter()
                .map(|&c| {
                    if c == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else {
                        ladder
                            .get((c - 1) as usize)
                            .cloned()
                            .unwrap_or_else(|| c.to_string())
                    }
                })
                .collect(),
            _ => match heap.object(value) {
                Some(RObject::String(vals)) => vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect(),
                Some(RObject::Integer(vals)) => vals.iter().map(|v| v.to_string()).collect(),
                Some(RObject::Real(vals)) => vals
                    .iter()
                    .map(|v| r_core::print::format_real(*v))
                    .collect(),
                Some(RObject::Logical(vals)) => vals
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
                _ => return Err(EvalError::TypeError("xtabs terms must be vectors").into()),
            },
        };
        columns.push(texts);
        let override_name = dot_names.get(term_names.len()).cloned().flatten();
        term_names
            .push(override_name.unwrap_or_else(|| r_core::print::deparse(heap, interner, *term)));
        factor_levels.push(column_levels);
    }
    if columns.is_empty() {
        return Err(EvalError::TypeError("xtabs requires terms").into());
    }
    let n = columns[0].len();
    // GNU's level arrangement exactly — factor columns preserve their level
    // ladder (including an NA level when constructed with exclude = NULL) and
    // apply `exclude` only when explicitly supplied; non-factor columns apply
    // `exclude` (defaulting to c(NA, NaN) unless addNA = TRUE) and sort unique
    // values with NA last, then addNA / drop.unused.levels run in order.
    let has_exclude = exclude_arg.is_some();
    let exclude_vals: Vec<String> = match exclude_arg {
        Some(ValueId::NIL) => Vec::new(),
        Some(val) => match heap.object(val) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            Some(RObject::Integer(vals)) => vals
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else {
                        v.to_string()
                    }
                })
                .collect(),
            Some(RObject::Real(vals)) => vals
                .iter()
                .map(|&v| {
                    if v.is_nan() {
                        "\0NA".to_string()
                    } else {
                        r_core::print::format_real(v)
                    }
                })
                .collect(),
            Some(RObject::Logical(vals)) => vals
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect(),
            _ => Vec::new(),
        },
        None => {
            if add_na {
                Vec::new()
            } else {
                vec!["\0NA".to_string(), "NaN".to_string()]
            }
        }
    };
    let levels: Vec<Vec<String>> = columns
        .iter()
        .enumerate()
        .map(|(j, col)| {
            let mut lv: Vec<String> = match &factor_levels[j] {
                Some(ladder) => {
                    let mut out = ladder.clone();
                    if has_exclude {
                        out.retain(|l| !exclude_vals.iter().any(|e| e == l));
                    }
                    out
                }
                None => {
                    let mut has_na = false;
                    let mut u: Vec<String> = Vec::new();
                    for item in col {
                        if item == "\0NA" {
                            has_na = true;
                        } else {
                            u.push(item.clone());
                        }
                    }
                    u.sort();
                    u.dedup();
                    if has_na {
                        u.push("\0NA".to_string());
                    }
                    u.retain(|l| !exclude_vals.iter().any(|e| e == l));
                    u
                }
            };
            if drop_unused {
                lv.retain(|l| col.iter().any(|observed| observed == l));
            }
            // When addNA is set and the column contains any missing value,
            // append an explicit NA level after the existing levels.
            if add_na
                && col.iter().any(|t| t == "\0NA" || t == " NA" || t == "NA")
                && !lv.iter().any(|l| l == "\0NA")
            {
                lv.push("\0NA".to_string());
            }
            lv
        })
        .collect();
    let dims: Vec<usize> = levels.iter().map(|l| l.len()).collect();
    let total: usize = dims.iter().product();
    // Preserve integer storage when summing integer weights (matching R's
    // integer sum() semantics); fall back to double only for real weights.
    let mut integer_weights = false;
    // GNU's weight arrangement exactly — a two-sided formula sums the LHS
    // column per bin exactly as xtabs' cross-classification arranges, the
    // result receding to double precision.
    let weights: Option<Vec<f64>> = if lhs != ValueId::NIL && data != ValueId::NIL {
        let column = match heap.object(lhs) {
            Some(RObject::Symbol { name, .. }) => {
                let want = interner.symbol_name(*name).to_string();
                let cols = match heap.object(data) {
                    Some(RObject::List(items)) => Some(items.clone()),
                    _ => None,
                };
                let mut found = ValueId::NIL;
                if let Some(items) = cols
                    && let Some(names_id) = get_attrib(heap, interner, data, "names")
                    && let Some(RObject::String(names)) = heap.object(names_id)
                {
                    for (i, nm) in names.iter().enumerate() {
                        if interner.string_text(*nm) == want && i < items.len() {
                            found = items[i];
                            break;
                        }
                    }
                }
                found
            }
            _ => ValueId::NIL,
        };
        let weight_col = if column != ValueId::NIL {
            column
        } else {
            eval(heap, interner, lhs, caller_env)?
        };
        integer_weights = matches!(heap.object(weight_col), Some(RObject::Integer(_)));
        Some(numeric_vector(heap, weight_col))
    } else if lhs != ValueId::NIL {
        let weight_col = eval(heap, interner, lhs, caller_env)?;
        integer_weights = matches!(heap.object(weight_col), Some(RObject::Integer(_)));
        Some(numeric_vector(heap, weight_col))
    } else {
        None
    };
    // GNU's na.fail arrangement exactly — the model frame refuses any
    // row carrying a missing entry in the terms or the weight column,
    // the handler's error surfacing exactly as na.action arranges.
    if na_action_name.as_deref() == Some("na.fail") {
        let term_na = columns
            .iter()
            .any(|col| col.iter().any(|t| t == "\0NA" || t == " NA" || t == "NA"));
        let weight_na = weights
            .as_ref()
            .is_some_and(|w| w.iter().any(|x| x.is_nan()));
        if term_na || weight_na {
            return Err(EvalError::Condition("missing values in object".to_string()).into());
        }
    }
    let mut counts = vec![0i32; total];
    let mut sums = vec![0.0f64; total];
    let mut int_sums = vec![0i64; total];
    for row in 0..n {
        let mut flat = 0usize;
        let mut stride = 1usize;
        let mut valid = true;
        for (j, col) in columns.iter().enumerate() {
            let text = &col[row];
            let has_na_level = levels[j].iter().any(|l| l == "\0NA");
            // GNU's addNA / factor-NA binning exactly — missing entries ride
            // the explicit NA level whenever the column carries one; otherwise
            // the row drops.
            let missingish = text == "\0NA" || (add_na && (text == " NA" || text == "NA"));
            if text == "\0NA" && !has_na_level {
                valid = false;
                break;
            }
            let probe = if missingish && has_na_level {
                "\0NA"
            } else {
                text.as_str()
            };
            match levels[j].iter().position(|l| l == probe) {
                Some(idx) => {
                    flat += idx * stride;
                    stride *= dims[j].max(1);
                }
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if valid && flat < total {
            match &weights {
                Some(w) => {
                    let wi = w.get(row).copied().unwrap_or(f64::NAN);
                    // Explicit na.omit drops rows with missing weights; the
                    // default and na.pass propagate NA through the sum.
                    if wi.is_nan() && na_action_name.as_deref() == Some("na.omit") {
                        continue;
                    }
                    if !wi.is_nan() || !na_rm {
                        sums[flat] += if wi.is_nan() && na_rm { 0.0 } else { wi };
                        if integer_weights && !wi.is_nan() {
                            int_sums[flat] += wi as i64;
                        }
                    }
                }
                None => counts[flat] += 1,
            }
        }
    }
    let values = match &weights {
        Some(_) if integer_weights => {
            // Convert accumulated integer sums back to i32, returning NA on
            // overflow to match R's integer summation.
            let ints: Vec<i32> = int_sums
                .iter()
                .map(|&s| {
                    if s > i32::MAX as i64 || s < i32::MIN as i64 {
                        r_core::object::NA_INTEGER
                    } else {
                        s as i32
                    }
                })
                .collect();
            heap.alloc(RObject::Integer(ints))
        }
        Some(_) => heap.alloc(RObject::Real(sums)),
        None => heap.alloc(RObject::Integer(counts)),
    };
    let dim_vec = heap.alloc(RObject::Integer(dims.iter().map(|&d| d as i32).collect()));
    // dimnames: one character vector per term, the list named by the
    // deparsed term text exactly as GNU.
    let dn_inners: Vec<ValueId> = levels
        .iter()
        .map(|lv| {
            let interned: Vec<r_core::intern::InternedStr> =
                lv.iter().map(|s| interner.intern_string(s)).collect();
            heap.alloc(RObject::String(interned))
        })
        .collect();
    let dn_list = heap.alloc(RObject::List(dn_inners));
    let term_interned: Vec<r_core::intern::InternedStr> = term_names
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let dn_names = heap.alloc(RObject::String(term_interned));
    let dn_list =
        copy_with_attrib(heap, interner, dn_list, "names", dn_names).map_err(RSignal::from)?;
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("xtabs"),
        interner.intern_string("table"),
    ]));
    let names_vec = heap.alloc(RObject::String(
        levels[0]
            .iter()
            .map(|s| interner.intern_string(s))
            .collect(),
    ));
    let with_dim =
        copy_with_attrib(heap, interner, values, "dim", dim_vec).map_err(RSignal::from)?;
    let with_dn =
        copy_with_attrib(heap, interner, with_dim, "dimnames", dn_list).map_err(RSignal::from)?;
    let with_class =
        copy_with_attrib(heap, interner, with_dn, "class", class).map_err(RSignal::from)?;
    if dims.len() == 1 {
        copy_with_attrib(heap, interner, with_class, "names", names_vec).map_err(RSignal::from)
    } else {
        Ok(with_class)
    }
}

/// tabulate(bin, nbins) — bin counts for positive integer positions;
/// NA, zero, negative, and out-of-range values drop exactly as GNU.
/// Non-integer numerics truncate toward zero.
pub fn tabulate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal tabulate contract exactly: the user-level closure in
    // tabulate.R performs numeric/factor validation and integer coercion,
    // while the internal accepts only an integer bin vector plus nbin.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let nbins_value = force_if_promise(heap, interner, operands[1])?;
    let Some(RObject::Integer(values)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid input").into());
    };
    let nbins = match heap.object(nbins_value) {
        Some(RObject::Integer(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Real(values)) => values
            .first()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    *v as i32
                }
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Logical(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        _ => r_core::object::NA_INTEGER,
    };
    if nbins == r_core::object::NA_INTEGER || nbins < 0 {
        return Err(EvalError::Condition("invalid 'nbin' argument".to_string()).into());
    }
    let nbins = nbins as usize;
    heap.check_allocation(nbins, size_of::<i32>())?;
    let mut counts = vec![0i32; nbins];
    for &value in values {
        if value != r_core::object::NA_INTEGER && value > 0 && value as usize <= nbins {
            counts[(value - 1) as usize] += 1;
        }
    }
    Ok(heap.alloc(RObject::Integer(counts)))
}

/// prop.table(x, margin) — x divided by its margin sums. The default sums
/// everything; margin 1 divides by row sums, margin 2 by column sums.
pub fn prop_table_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "margin"])?;
    let x = bound[0].ok_or(EvalError::TypeError("prop.table requires x"))?;
    let values = numeric_vector(heap, x);
    let dims: Vec<i32> = get_attrib(heap, interner, x, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let margin: Option<i32> = bound[1]
        .filter(|v| !matches!(heap.object(*v), Some(RObject::Nil) | None))
        .and_then(|v| first_real(heap, v).ok())
        .map(|v| v as i32);
    let total: f64 = values.iter().sum();
    let mut divisors = vec![total; values.len()];
    if let (Some(m), 2) = (margin, dims.len()) {
        let nrow = dims[0] as usize;
        let ncol = dims[1] as usize;
        if m == 1 {
            // Row sums — rows are strided by 1 in column-major order.
            for r in 0..nrow {
                let mut s = 0.0;
                for c in 0..ncol {
                    s += values[r + c * nrow];
                }
                for c in 0..ncol {
                    divisors[r + c * nrow] = s;
                }
            }
        } else if m == 2 {
            for c in 0..ncol {
                let mut s = 0.0;
                for r in 0..nrow {
                    s += values[r + c * nrow];
                }
                for r in 0..nrow {
                    divisors[r + c * nrow] = s;
                }
            }
        }
    }
    let out: Vec<f64> = values
        .iter()
        .zip(divisors.iter())
        .map(|(v, d)| if *d == 0.0 { f64::NAN } else { v / d })
        .collect();
    let mut result = heap.alloc(RObject::Real(out));
    if !dims.is_empty() {
        let dims_obj = heap.alloc(RObject::Integer(dims));
        result =
            copy_with_attrib(heap, interner, result, "dim", dims_obj).map_err(RSignal::from)?;
    }
    if let Some(dn) = get_attrib(heap, interner, x, "dimnames") {
        result = copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)?;
    }
    Ok(result)
}
