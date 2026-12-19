use super::super::*;
use super::attributes::{
    arithmetic_warning, array_dim_attribute, dim_values, finalize_array_binary_result,
};
use super::complex::as_complex_vec;
use super::numeric::{as_reals, fold_numeric, numeric_operands};
use super::ops::{difftime_seconds, eval_ops_operands};

pub fn comparison(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU do_relop evaluates the actual-argument spine, tries Ops group
    // dispatch, and only then enforces binary arity. The order is visible
    // for calls such as `!=`(x) whose dispatched method never uses e2.
    let roots = heap.eval.eval_roots.frame();
    let operands = eval_ops_operands(heap, interner, args, caller_env, &roots)?;
    // The argument spine and materialized operands are rooted during
    // evaluation. Dispatch may retain additional untracked temporaries.
    let _opaque = heap.enter_opaque_primitive();
    let classed = operands
        .iter()
        .take(2)
        .any(|&v| get_attrib(heap, interner, v, "class").is_some());
    if classed
        && let Some(value) =
            dispatch::group_method(heap, interner, "Ops", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands.len() != 2 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    let left = operands[0];
    let right = operands[1];
    let result = comparison_inner(heap, interner, op, args, caller_env, operands)?;
    // GNU's attribute lattice exactly — comparisons carry the matrix
    // dimensions, dimnames and element names of the longer operand,
    // class never propagating through the logical result.
    let mut out = result;
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let source = if left_len >= right_len { left } else { right };
    let alt = if left_len >= right_len { right } else { left };
    if get_attrib(heap, interner, out, "dim").is_none() {
        let dim_source = if get_attrib(heap, interner, source, "dim").is_some() {
            source
        } else {
            alt
        };
        if let Some(dim) = get_attrib(heap, interner, dim_source, "dim")
            && vector_length(heap, out).unwrap_or(0) == vector_length(heap, dim_source).unwrap_or(0)
        {
            out = copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)?;
            if let Some(dn) = get_attrib(heap, interner, dim_source, "dimnames") {
                out =
                    copy_with_attrib(heap, interner, out, "dimnames", dn).map_err(RSignal::from)?;
            }
        }
    }
    if get_attrib(heap, interner, out, "names").is_none()
        && get_attrib(heap, interner, out, "dim").is_none()
        && let Some(nm) = get_attrib(heap, interner, source, "names")
        && vector_length(heap, out).unwrap_or(0) == vector_length(heap, source).unwrap_or(0)
    {
        out = copy_with_attrib(heap, interner, out, "names", nm).map_err(RSignal::from)?;
    }
    Ok(out)
}

fn compare_raw_pair(heap: &mut Heap, op: PrimitiveId, left: ValueId, right: ValueId) -> EvalResult {
    let (Some(RObject::Raw(lefts)), Some(RObject::Raw(rights))) =
        (heap.object(left), heap.object(right))
    else {
        unreachable!("compare_raw_pair called on non-raw operands");
    };
    let len = lefts.len().max(rights.len());
    if lefts.is_empty() || rights.is_empty() {
        return Ok(heap.alloc(RObject::Logical(vec![])));
    }
    heap.check_allocation(len, size_of::<i32>())?;
    let out: Vec<i32> = (0..len)
        .map(|i| {
            let a = lefts[i % lefts.len()];
            let b = rights[i % rights.len()];
            let result = match op {
                LT => a < b,
                GT => a > b,
                LE => a <= b,
                GE => a >= b,
                EQ => a == b,
                _ => a != b,
            };
            result as i32
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

fn compare_data_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
    side: usize,
) -> Result<Option<ValueId>, RSignal> {
    let frame = operands[side];
    let other = operands[1 - side];
    let frame_on_left = side == 0;
    let (nrow, ncol) = data_frame_shape(heap, interner, frame).unwrap_or((0, 0));
    let columns: Vec<ValueId> = match heap.object(frame) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let rhs_len = vector_length(heap, other).unwrap_or(0);
    if rhs_len != ncol && rhs_len != 1 {
        return Ok(None);
    }
    let mut out: Vec<i32> = Vec::with_capacity(nrow * ncol);
    for (j, col) in columns.iter().take(ncol).enumerate() {
        let col_reals = reals_of_value(heap, *col).unwrap_or_default();
        let rhs_reals = reals_of_value(heap, other).unwrap_or_default();
        let scalar = rhs_reals
            .get(if rhs_len == 1 { 0 } else { j })
            .copied()
            .unwrap_or(f64::NAN);
        for i in 0..nrow {
            let a = col_reals.get(i).copied().unwrap_or(f64::NAN);
            let (left, right) = if frame_on_left {
                (a, scalar)
            } else {
                (scalar, a)
            };
            let result = if left.is_nan() || right.is_nan() {
                r_core::object::NA_INTEGER
            } else {
                let truth = match op {
                    EQ => left == right,
                    NE => left != right,
                    LT => left < right,
                    LE => left <= right,
                    GT => left > right,
                    GE => left >= right,
                    _ => false,
                };
                if truth { 1 } else { 0 }
            };
            out.push(result);
        }
    }
    let logical = heap.alloc(RObject::Logical(out));
    let dim = heap.alloc(RObject::Integer(vec![nrow as i32, ncol as i32]));
    copy_with_attrib(heap, interner, logical, "dim", dim)
        .map(Some)
        .map_err(RSignal::from)
}

fn compare_factors(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
    left_factor: bool,
    right_factor: bool,
) -> EvalResult {
    let left_is_string =
        matches!(heap.object(operands[0]), Some(RObject::String(_))) && !left_factor;
    let right_is_string =
        matches!(heap.object(operands[1]), Some(RObject::String(_))) && !right_factor;
    // Factor-vs-factor: the level sets must agree exactly — GNU errors
    // otherwise. Codes compare directly with NA propagation.
    if left_factor && right_factor {
        let left_levels: Vec<String> = match get_attrib(heap, interner, operands[0], "levels") {
            Some(l) => string_vec(heap, interner, l),
            None => Vec::new(),
        };
        let right_levels: Vec<String> = match get_attrib(heap, interner, operands[1], "levels") {
            Some(l) => string_vec(heap, interner, l),
            None => Vec::new(),
        };
        if left_levels != right_levels {
            return Err(EvalError::TypeError("level sets of factors are different").into());
        }
        let lefts: Vec<i32> = match heap.object(operands[0]) {
            Some(RObject::Integer(vals)) => vals.clone(),
            _ => Vec::new(),
        };
        let rights: Vec<i32> = match heap.object(operands[1]) {
            Some(RObject::Integer(vals)) => vals.clone(),
            _ => Vec::new(),
        };
        let len = lefts.len().max(rights.len());
        if len == 0 {
            return Ok(heap.alloc(RObject::Logical(vec![])));
        }
        let mut out: Vec<i32> = Vec::with_capacity(len);
        for i in 0..len {
            let a = lefts[i % lefts.len().max(1)];
            let b = rights[i % rights.len().max(1)];
            if a == r_core::object::NA_INTEGER || b == r_core::object::NA_INTEGER {
                out.push(r_core::object::NA_INTEGER);
                continue;
            }
            let result = match op {
                LT => a < b,
                GT => a > b,
                LE => a <= b,
                GE => a >= b,
                EQ => a == b,
                _ => a != b,
            };
            out.push(result as i32);
        }
        return Ok(heap.alloc(RObject::Logical(out)));
    }
    // Factor vs character — equality compares labels; ordering on
    // ordered factors converts the string through its level index.
    let (factor_side, string_side, factor_levels) = if left_factor {
        let levels = match get_attrib(heap, interner, operands[0], "levels") {
            Some(l) => string_vec(heap, interner, l),
            None => Vec::new(),
        };
        (operands[0], operands[1], levels)
    } else {
        let levels = match get_attrib(heap, interner, operands[1], "levels") {
            Some(l) => string_vec(heap, interner, l),
            None => Vec::new(),
        };
        (operands[1], operands[0], levels)
    };
    let flipped = !left_factor;
    let _ = (left_is_string, right_is_string);
    let codes: Vec<i32> = match heap.object(factor_side) {
        Some(RObject::Integer(vals)) => vals.clone(),
        _ => Vec::new(),
    };
    let strings = string_vec(heap, interner, string_side);
    // A zero-length operand makes the comparison zero-length in GNU;
    // it is never recycled against the longer factor payload.
    if codes.is_empty() || strings.is_empty() {
        return Ok(heap.alloc(RObject::Logical(vec![])));
    }
    let len = codes.len().max(strings.len());
    let mut out: Vec<i32> = Vec::with_capacity(len);
    for i in 0..len {
        let code = codes[i % codes.len().max(1)];
        let text = &strings[i % strings.len().max(1)];
        if code == r_core::object::NA_INTEGER || text == "\0NA" {
            out.push(r_core::object::NA_INTEGER);
            continue;
        }
        let label = factor_levels
            .get((code as usize).saturating_sub(1))
            .cloned()
            .unwrap_or_default();
        let result = match op {
            EQ | NE => {
                let eq = &label == text;
                if op == EQ { eq } else { !eq }
            }
            _ => {
                // Ordering: the string resolves through its level index
                // exactly as GNU's ordered-factor method.
                let text_index = factor_levels
                    .iter()
                    .position(|l| l == text)
                    .map(|p| p as i32 + 1);
                match text_index {
                    Some(ti) => {
                        let (a, b) = if flipped { (ti, code) } else { (code, ti) };
                        match op {
                            LT => a < b,
                            GT => a > b,
                            LE => a <= b,
                            _ => a >= b,
                        }
                    }
                    None => {
                        out.push(r_core::object::NA_INTEGER);
                        continue;
                    }
                }
            }
        };
        out.push(result as i32);
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

fn compare_temporal_strings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
) -> EvalResult {
    let posix = is_posixct_classed(heap, interner, operands[0])
        || is_posixct_classed(heap, interner, operands[1]);
    let parse = |text: &str| -> Result<Option<f64>, EvalError> {
        if text == "\0NA" {
            return Ok(None);
        }
        let parsed = if posix {
            r_core::civil::parse_iso_datetime(text).map(|v| v as f64)
        } else {
            r_core::civil::parse_iso(text).map(|v| v as f64)
        };
        match parsed {
            Some(v) => Ok(Some(v)),
            None => Err(EvalError::TypeError(
                "character string is not in a standard unambiguous format",
            )),
        }
    };
    let numerify = |side: ValueId| -> Result<Vec<Option<f64>>, EvalError> {
        if matches!(heap.object(side), Some(RObject::String(_))) {
            let mut out = Vec::new();
            for text in string_vec(heap, interner, side) {
                out.push(parse(&text)?);
            }
            Ok(out)
        } else {
            let vals = match heap.object(side) {
                Some(RObject::Real(vals)) => vals
                    .iter()
                    .map(|v| if v.is_nan() { None } else { Some(*v) })
                    .collect(),
                Some(RObject::Integer(vals)) => vals
                    .iter()
                    .map(|v| {
                        if *v == r_core::object::NA_INTEGER {
                            None
                        } else {
                            Some(*v as f64)
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Ok(vals)
        }
    };
    let lefts = numerify(operands[0]).map_err(RSignal::from)?;
    let rights = numerify(operands[1]).map_err(RSignal::from)?;
    let len = lefts.len().max(rights.len());
    let mut out: Vec<i32> = Vec::with_capacity(len);
    for i in 0..len {
        let a = lefts[i % lefts.len().max(1)];
        let b = rights[i % rights.len().max(1)];
        match (a, b) {
            (Some(x), Some(y)) => {
                let result = match op {
                    LT => x < y,
                    GT => x > y,
                    LE => x <= y,
                    GE => x >= y,
                    EQ => x == y,
                    _ => x != y,
                };
                out.push(result as i32);
            }
            _ => out.push(r_core::object::NA_INTEGER),
        }
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

fn compare_strings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
    original: [ValueId; 2],
) -> EvalResult {
    // GNU's coercion lattice exactly — logical, integer and real
    // operands coercing to character exactly as the type arrangement
    // arranges, NA propagating as NA exactly as coerce.c arranges.
    let coerce_strings = |heap: &Heap, interner: &mut SymbolInterner, v: ValueId| -> Vec<String> {
        match heap.object(v) {
            Some(RObject::Logical(vals)) => vals
                .iter()
                .map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else if *x != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect(),
            Some(RObject::Integer(vals)) => vals
                .iter()
                .map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        "\0NA".to_string()
                    } else {
                        x.to_string()
                    }
                })
                .collect(),
            Some(RObject::Real(vals)) => vals
                .iter()
                .map(|x| {
                    if x.is_nan() {
                        "\0NA".to_string()
                    } else {
                        r_core::print::format_real(*x)
                    }
                })
                .collect(),
            _ => string_vec(heap, interner, v),
        }
    };
    // GNU's encoding-aware comparison exactly — latin1-marked content
    // decoding byte-wise and UTF-8 parsing natively, so one text in
    // two encodings compares equal exactly as relop.c arranges. The
    // canonical form is the translated Unicode text; untranslatable
    // invalid sequences keep their raw bytes exactly as the exact
    // fallback arranges.
    let canonicalize =
        |heap: &Heap, interner: &SymbolInterner, v: ValueId, coerced: Vec<String>| -> Vec<String> {
            match heap.object(v) {
                Some(RObject::String(vals)) => vals
                    .iter()
                    .map(|id| {
                        let bytes = interner.string_bytes(*id);
                        if bytes == b"\0NA" {
                            return "\0NA".to_string();
                        }
                        let mark = interner.enc_mark(*id);
                        match mark {
                            r_core::intern::EncMark::Latin1 => {
                                bytes.iter().map(|b| *b as char).collect()
                            }
                            _ => match std::str::from_utf8(bytes) {
                                Ok(text) => text.to_string(),
                                Err(_) => String::from_utf8_lossy(bytes).into_owned(),
                            },
                        }
                    })
                    .collect(),
                _ => coerced,
            }
        };
    let left_coerced = coerce_strings(heap, interner, operands[0]);
    let right_coerced = coerce_strings(heap, interner, operands[1]);
    let lefts = canonicalize(heap, interner, operands[0], left_coerced);
    let rights = canonicalize(heap, interner, operands[1], right_coerced);
    let len = lefts.len().max(rights.len());
    if len == 0 || lefts.is_empty() || rights.is_empty() {
        // GNU's zero-length discipline exactly: an empty operand
        // collapses the comparison to logical(0) — no error.
        let result = heap.alloc(RObject::Logical(vec![]));
        return finalize_array_binary_result(heap, interner, original[0], original[1], result);
    }
    let mut out: Vec<i32> = Vec::with_capacity(len);
    // GNU's relop.c lattice exactly: equality is byte-exact while the
    // ordering operators resolve through the session's Scollate —
    // unsigned byte order in the C/POSIX locale, the alphabetic
    // collation in UTF-8 locale families.
    let collate = heap.io.locale_collate.clone();
    for i in 0..len {
        let a = &lefts[i % lefts.len()];
        let b = &rights[i % rights.len()];
        if a == "\0NA" || b == "\0NA" {
            out.push(r_core::object::NA_INTEGER);
            continue;
        }
        let ordering = r_core::locale::scollate_cmp_text(&collate, a.as_str(), b.as_str());
        let result = match op {
            LT => ordering == std::cmp::Ordering::Less,
            GT => ordering == std::cmp::Ordering::Greater,
            LE => ordering != std::cmp::Ordering::Greater,
            GE => ordering != std::cmp::Ordering::Less,
            EQ => a == b,
            _ => a != b,
        };
        out.push(if result { 1 } else { 0 });
    }
    let result = heap.alloc(RObject::Logical(out));
    finalize_array_binary_result(heap, interner, original[0], original[1], result)
}

fn comparison_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    mut operands: Vec<ValueId>,
) -> EvalResult {
    for operand in &mut operands {
        let spelling = match heap.object(*operand) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
            Some(RObject::Language { .. }) => r_core::print::deparse_with_control(
                heap,
                interner,
                *operand,
                r_core::print::DEFAULT_DEPARSE_OPTS | r_core::print::DIGITS17,
            ),
            _ => continue,
        };
        if !matches!(op, EQ | NE) {
            let operator = match op {
                LT => "<",
                LE => "<=",
                GT => ">",
                _ => ">=",
            };
            return Err(EvalError::Condition(format!(
                "comparison ({operator}) is not possible for language types"
            ))
            .into());
        }
        *operand = heap.alloc(RObject::String(vec![interner.intern_string(&spelling)]));
    }
    // GNU's Ops.POSIXt conversion exactly — POSIXlt operands compare
    // through their instants exactly as the group method arranges.
    for operand in &mut operands {
        let original = *operand;
        if is_posixlt_classed(heap, interner, original)
            && let Some(epochs) = posixlt_to_epochs(heap, interner, original)?
        {
            let mut ct = heap.alloc(RObject::Real(epochs));
            let class = heap.alloc(RObject::String(vec![
                interner.intern_string("POSIXct"),
                interner.intern_string("POSIXt"),
            ]));
            ct = copy_with_attrib(heap, interner, ct, "class", class).map_err(RSignal::from)?;
            if let Some(tzone) = get_attrib(heap, interner, original, "tzone") {
                let zones = string_vec(heap, interner, tzone);
                if let Some(first) = zones.into_iter().next()
                    && !first.is_empty()
                {
                    let tz_scalar =
                        heap.alloc(RObject::String(vec![interner.intern_string(&first)]));
                    ct = copy_with_attrib(heap, interner, ct, "tzone", tz_scalar)
                        .map_err(RSignal::from)?;
                }
            }
            if let Some(RObject::List(fields)) = heap.object(original).cloned() {
                let names_attr =
                    get_attrib(heap, interner, original, "names").unwrap_or(ValueId::NIL);
                let comp_names: Vec<String> = match heap.object(names_attr) {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect(),
                    _ => Vec::new(),
                };
                if let Some(yi) = comp_names.iter().position(|n| n == "year")
                    && let Some(elem_names) = get_attrib(heap, interner, fields[yi], "names")
                {
                    ct = copy_with_attrib(heap, interner, ct, "names", elem_names)
                        .map_err(RSignal::from)?;
                }
            }
            *operand = ct;
        }
    }

    // GNU's Ops.factor routing exactly — comparisons on a factor dispatch
    // to the group method exactly as the class lattice arranges.
    {
        let left_factor = is_factor(heap, interner, operands[0])
            || is_ordered_classed(heap, interner, operands[0]);
        let right_factor = is_factor(heap, interner, operands[1])
            || is_ordered_classed(heap, interner, operands[1]);
        if left_factor || right_factor {
            let ordered_involved = is_ordered_classed(heap, interner, operands[0])
                || is_ordered_classed(heap, interner, operands[1]);
            let method = if ordered_involved {
                "Ops.ordered"
            } else {
                "Ops.factor"
            };
            let raw = raw_args(heap, args);
            if let Some(routed) =
                eval_ops_method_call(heap, interner, method, op, &raw, 2, caller_env)
            {
                return routed;
            }
        }
    }

    // GNU relop.c checks isVector after Ops dispatch and language
    // conversion, before recycling, coercion or an empty-vector result.
    if operands.iter().any(|&v| {
        v != ValueId::NIL
            && heap
                .object(v)
                .and_then(r_core::altrep::vector_len)
                .is_none()
    }) {
        let operator = dispatch::ops_generic_name(op);
        return Err(EvalError::Condition(format!(
            "comparison ({operator}) is possible only for atomic and list types"
        ))
        .into());
    }
    if let (Some(a), Some(b)) = (
        array_dim_attribute(heap, interner, operands[0]),
        array_dim_attribute(heap, interner, operands[1]),
    ) && dim_values(heap, a) != dim_values(heap, b)
    {
        return Err(EvalError::Condition("non-conformable arrays".to_owned()).into());
    }
    // GNU treats NULL as integer(0). In particular a raw operand
    // requires no promotion when there are no elements to compare.
    if operands.contains(&ValueId::NIL) {
        let result = heap.alloc(RObject::Logical(Vec::new()));
        return finalize_array_binary_result(heap, interner, operands[0], operands[1], result);
    }
    // GNU relop.c length-mismatch warning: whenever both operands are
    // non-empty and the longer length is not a multiple of the shorter,
    // emit the standard recycling warning before the elementwise fold.
    {
        let left_len = vector_length(heap, operands[0]).unwrap_or(0);
        let right_len = vector_length(heap, operands[1]).unwrap_or(0);
        if left_len > 0
            && right_len > 0
            && if left_len > right_len {
                !left_len.is_multiple_of(right_len)
            } else {
                !right_len.is_multiple_of(left_len)
            }
        {
            arithmetic_warning(
                heap,
                interner,
                &operands,
                "longer object length is not a multiple of shorter object length",
                caller_env,
            )?;
        }
    }

    // GNU relop.c coerces a Raw operand up to the other operand's atomic type
    // (logical, integer, double, complex, or character) when only one side is Raw.
    let operands = {
        let mut ops = operands;
        let coerce_raw_to = |heap: &mut Heap,
                             interner: &mut SymbolInterner,
                             raw_id: ValueId,
                             other_id: ValueId|
         -> Option<ValueId> {
            let bytes = match heap.object(raw_id) {
                Some(RObject::Raw(v)) => v,
                _ => return None,
            };
            let coerced = match heap.object(other_id) {
                Some(RObject::Logical(_)) => {
                    RObject::Logical(bytes.iter().map(|&b| i32::from(b != 0)).collect())
                }
                Some(RObject::Integer(_)) => {
                    RObject::Integer(bytes.iter().map(|&b| i32::from(b)).collect())
                }
                Some(RObject::Real(_)) => {
                    RObject::Real(bytes.iter().map(|&b| f64::from(b)).collect())
                }
                Some(RObject::Complex(_)) => RObject::Complex(
                    bytes
                        .iter()
                        .map(|&b| r_core::object::RComplex {
                            r: f64::from(b),
                            i: 0.0,
                        })
                        .collect(),
                ),
                Some(RObject::String(_)) => RObject::String(
                    bytes
                        .iter()
                        .map(|&b| interner.intern_string(&format!("{b:02x}")))
                        .collect(),
                ),
                _ => return None,
            };
            Some(heap.alloc(coerced))
        };
        if let Some(coerced) = coerce_raw_to(heap, interner, ops[0], ops[1]) {
            ops[0] = coerced;
        } else if let Some(coerced) = coerce_raw_to(heap, interner, ops[1], ops[0]) {
            ops[1] = coerced;
        }
        ops
    };
    let converted_roots = heap.eval.eval_roots.frame();
    // GNU Ops.difftime: only rescale to seconds when BOTH operands are
    // difftime; comparing a difftime against a plain numeric compares
    // the unscaled numeric values directly.
    let operands = {
        let mut ops = operands;
        if is_difftime_classed(heap, interner, ops[0])
            && is_difftime_classed(heap, interner, ops[1])
        {
            for op in ops.iter_mut() {
                *op = difftime_seconds(heap, interner, *op)?;
                converted_roots.protect(*op);
            }
        }
        ops
    };
    // Character comparisons use the same elementwise deparse for
    // expressions and lists as as.character(). Keep the original shape
    // because coercion drops the input names and dimensions.
    let original = [operands[0], operands[1]];
    let frame_involved = data_frame_shape(heap, interner, operands[0]).is_some()
        || data_frame_shape(heap, interner, operands[1]).is_some();
    let left_list = matches!(
        heap.object(operands[0]),
        Some(RObject::List(_) | RObject::Expression(_))
    );
    let right_list = matches!(
        heap.object(operands[1]),
        Some(RObject::List(_) | RObject::Expression(_))
    );
    let mut operands = operands;
    if !frame_involved && (left_list || right_list) {
        if operands.iter().any(|&v| vector_length(heap, v) == Some(0)) {
            let result = heap.alloc(RObject::Logical(vec![]));
            return finalize_array_binary_result(heap, interner, original[0], original[1], result);
        }
        if left_list && right_list {
            return Err(RSignal::Error(EvalError::TypeError(
                "comparison of these types is not implemented",
            )));
        }
        let (list_idx, atom_idx) = if left_list { (0, 1) } else { (1, 0) };
        let list = operands[list_idx];
        let coerced = match heap.object(operands[atom_idx]) {
            Some(RObject::String(_)) => coerce_character(heap, interner, list),
            Some(RObject::Complex(_)) => coercion::coerce_complex(heap, interner, list, caller_env),
            Some(RObject::Real(_)) => {
                coercion::coerce_double(heap, interner, list, Some(caller_env))
            }
            Some(RObject::Integer(_)) => coerce_integer(heap, interner, list, caller_env),
            Some(RObject::Logical(_)) => coerce_logical(heap, interner, list),
            Some(RObject::Raw(_)) => coercion::coerce_raw(heap, interner, list, caller_env),
            _ => {
                return Err(
                    EvalError::TypeError("comparison of these types is not implemented").into(),
                );
            }
        };
        // coerceVectorList signals error(), which inherits the closure
        // call. Errors from relop.c itself use the operator's call.
        operands[list_idx] = converted_roots.protect(coerced.inspect_err(|signal| {
            if matches!(signal, RSignal::Error(_)) && heap.conditions.error_call == ValueId::NIL {
                let call = r_core::apply::condition_call(heap, interner);
                let call = if call == ValueId::NIL {
                    ValueId::NO_CALL
                } else {
                    call
                };
                r_core::eval::set_error_call(heap, interner, call);
            }
        })?);
    }
    // A list compared with raw becomes a raw vector too.
    if matches!(heap.object(operands[0]), Some(RObject::Raw(_)))
        && matches!(heap.object(operands[1]), Some(RObject::Raw(_)))
    {
        return compare_raw_pair(heap, op, operands[0], operands[1]);
    }
    // GNU's Ops.data.frame exactly: a frame measured against an atomic
    // vector answers the column-wise logical matrix — column j against
    // the vector's j-th element, single vectors recycling across every
    // column, row order column-major exactly as frame storage arranges.
    let df_side = if data_frame_shape(heap, interner, operands[0]).is_some() {
        Some(0usize)
    } else if data_frame_shape(heap, interner, operands[1]).is_some() {
        Some(1usize)
    } else {
        None
    };
    if let Some(side) = df_side
        && let Some(result) = compare_data_frame(heap, interner, op, &operands, side)?
    {
        return Ok(result);
    }
    // Character comparison has precedence over complex comparison.
    if operands
        .iter()
        .any(|&v| matches!(heap.object(v), Some(RObject::Complex(_))))
    {
        if operands
            .iter()
            .any(|&v| matches!(heap.object(v), Some(RObject::String(_))))
        {
            for operand in &mut operands {
                if matches!(heap.object(*operand), Some(RObject::Complex(_))) {
                    let labels = coercion::character_labels(heap, interner, *operand)?;
                    *operand = converted_roots.protect(heap.alloc(RObject::String(labels)));
                }
            }
        } else {
            let a = as_complex_vec(heap, interner, operands[0])?;
            let b = as_complex_vec(heap, interner, operands[1])?;
            if a.is_empty() || b.is_empty() {
                return Ok(heap.alloc(RObject::Logical(Vec::new())));
            }
            if op != EQ && op != NE {
                return Err(EvalError::TypeError("invalid comparison with complex values").into());
            }
            let out = (0..a.len().max(b.len()))
                .map(|i| {
                    let x = a[i % a.len()];
                    let y = b[i % b.len()];
                    if x.r.is_nan() || x.i.is_nan() || y.r.is_nan() || y.i.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        i32::from((op == EQ) == (x.r == y.r && x.i == y.i))
                    }
                })
                .collect();
            return Ok(heap.alloc(RObject::Logical(out)));
        }
    }
    // Classed comparison matrix — datetime and ordered-factor operands
    // intercept before the plain character lattice exactly as GNU's
    // Ops.Date/Ops.POSIXct/Ops.factor methods.
    let left_ordered = is_ordered_classed(heap, interner, operands[0]);
    let right_ordered = is_ordered_classed(heap, interner, operands[1]);
    let left_factor = left_ordered || is_factor(heap, interner, operands[0]);
    let right_factor = right_ordered || is_factor(heap, interner, operands[1]);
    if left_factor || right_factor {
        return compare_factors(heap, interner, op, &operands, left_factor, right_factor);
    }
    // Date/POSIXct vs character — strings parse into the temporal lattice
    // exactly as GNU's coercion; failures raise the unambiguous-format
    // error, NA_character_ poisons to NA.
    let left_temporal = is_date_classed(heap, interner, operands[0])
        || is_posixct_classed(heap, interner, operands[0]);
    let right_temporal = is_date_classed(heap, interner, operands[1])
        || is_posixct_classed(heap, interner, operands[1]);
    if (left_temporal || right_temporal)
        && (matches!(heap.object(operands[0]), Some(RObject::String(_)))
            || matches!(heap.object(operands[1]), Some(RObject::String(_))))
    {
        return compare_temporal_strings(heap, interner, op, &operands);
    }
    // GNU character comparison: when either operand is character the other
    // coerces, equality is exact and ordering lexicographic, and NA or NaN
    // participation poisons the element to NA logical exactly as numerics.
    let either_string = matches!(heap.object(operands[0]), Some(RObject::String(_)))
        || matches!(heap.object(operands[1]), Some(RObject::String(_)));
    if either_string {
        return compare_strings(heap, interner, op, &operands, original);
    }
    let left = numeric_operands(heap, operands[0]).map_err(RSignal::from)?;
    let right = numeric_operands(heap, operands[1]).map_err(RSignal::from)?;
    let a = as_reals(left);
    let b = as_reals(right);
    let folded = fold_numeric(a, b, op, |x, y| {
        // GNU: any NaN operand (NA or NaN) poisons the comparison to NA
        // logical — NaN comparisons are never simply false.
        if x.is_nan() || y.is_nan() {
            return r_core::object::NA_INTEGER as f64;
        }
        let result = match op {
            LT => x < y,
            GT => x > y,
            LE => x <= y,
            GE => x >= y,
            EQ => x == y,
            _ => x != y,
        };
        if result { 1.0 } else { 0.0 }
    })
    .map_err(RSignal::from)?;
    let result = heap.alloc(RObject::Logical(
        folded.into_iter().map(|v| v as i32).collect(),
    ));
    finalize_array_binary_result(heap, interner, operands[0], operands[1], result)
}
