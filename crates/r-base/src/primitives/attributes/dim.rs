//! Dimension (`dim<-`, `dimnames<-`), margin (`rownames`/`colnames`), and `tsp<-` primitives.

use super::super::*;
use super::attr::remove_attrib;
use super::names::{names_target_length, tagged_copy};

pub(super) fn set_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's array dimnames replacement exactly: the value is a list whose
    // length may be short — missing tail elements pad as NULL — but never
    // longer than dim; each non-NULL element coerces as.character, a
    // zero-length element settling as NULL exactly as character(0) does.
    if value != ValueId::NIL
        && let Some(dim_id) = get_attrib(heap, interner, object, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
    {
        let Some(RObject::List(items)) = heap.object(value).cloned() else {
            return Err(EvalError::Condition("'dimnames' must be a list".to_string()).into());
        };
        if items.is_empty() {
            return copy_with_attrib(heap, interner, object, "dimnames", ValueId::NIL)
                .map_err(RSignal::from);
        }
        if items.len() > dims.len() {
            return Err(EvalError::Condition(format!(
                "length of 'dimnames' [{}] must match that of 'dims' [{}]",
                items.len(),
                dims.len()
            ))
            .into());
        }
        let mut padded = Vec::with_capacity(dims.len());
        for (index, &extent) in dims.iter().enumerate() {
            let mut element = items.get(index).copied().unwrap_or(ValueId::NIL);
            if element != ValueId::NIL {
                if !matches!(heap.object(element), Some(RObject::String(_))) {
                    let materialized = materialize_operand(heap, element)?;
                    if !matches!(
                        heap.object(materialized),
                        Some(
                            RObject::Logical(_)
                                | RObject::Integer(_)
                                | RObject::Real(_)
                                | RObject::Complex(_)
                                | RObject::Raw(_)
                                | RObject::String(_)
                                | RObject::List(_)
                                | RObject::Expression(_)
                        )
                    ) {
                        let source = r_core::prim::type_name(heap, materialized);
                        return Err(EvalError::Condition(format!(
                            "invalid type ({source}) for 'dimnames' (must be a vector)"
                        ))
                        .into());
                    }
                    element = coercion::coerce_character(heap, interner, materialized)?;
                }
                let len = vector_length(heap, element).unwrap_or(0);
                if len == 0 {
                    element = ValueId::NIL;
                } else if len != extent.max(0) as usize {
                    return Err(EvalError::Condition(format!(
                        "length of 'dimnames' [{}] not equal to array extent",
                        index + 1
                    ))
                    .into());
                }
            }
            padded.push(element);
        }
        // Preserve labels on the dimension list, including unnamed margins.
        let attrs = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
        let object = if let [axis] = padded.as_slice()
            && *axis != ValueId::NIL
            && matches!(heap.object(object), Some(RObject::Pairlist { .. }))
        {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(value);
            tagged_copy(heap, interner, object, *axis, true, caller_env)?
        } else {
            object
        };
        let validated = heap.alloc(RObject::List(padded));
        if let Some(slot) = heap.get_mut(validated) {
            slot.attrib = attrs;
        }
        return copy_with_attrib(heap, interner, object, "dimnames", validated)
            .map_err(RSignal::from);
    }
    if value != ValueId::NIL {
        return Err(EvalError::TypeError("'dimnames' applied to non-array").into());
    }
    copy_with_attrib(heap, interner, object, "dimnames", value).map_err(RSignal::from)
}

/// rownames/colnames: element one/two of the dimnames attribute, honoring
/// GNU's `do.NULL = TRUE` and `prefix = "row" | "col"` arguments.
pub fn rowcolnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    rows: bool,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "do.NULL", "prefix"],
    )?;
    let x = slots[0].ok_or_else(|| {
        RSignal::from(EvalError::Condition(
            "argument \"x\" is missing, with no default".to_string(),
        ))
    })?;
    let do_null = slots[1]
        .and_then(|v| logical_or_na(heap, v))
        .unwrap_or(true);
    let prefix = slots[2]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| if rows { "row" } else { "col" }.to_string());

    let found: Option<ValueId> = if let Some(dimnames) = get_attrib(heap, interner, x, "dimnames") {
        let index = if rows { 0 } else { 1 };
        match heap.object(dimnames) {
            Some(RObject::List(items)) => items
                .get(index)
                .copied()
                .filter(|&v| v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil))),
            _ => None,
        }
    } else if !rows
        && super::super::dataframe::data_frame_shape(heap, interner, x).is_some()
        && let Some(names) = get_attrib(heap, interner, x, "names")
    {
        Some(names)
    } else if rows && let Some(v) = get_attrib(heap, interner, x, "row.names") {
        // rownames() exposes character labels even though the
        // data.frame attribute itself may carry GNU's integer
        // automatic row-name vector.
        let resolved = match heap.object(v) {
            Some(RObject::Integer(entries)) => {
                // The compact c(NA, -n) encoding materializes
                // the sequence; explicit NA labels read as the
                // literal text "NA" exactly as GNU.
                let values: Vec<String> =
                    if entries.len() == 2 && entries[0] == r_core::object::NA_INTEGER {
                        (1..=entries[1].unsigned_abs())
                            .map(|i| i.to_string())
                            .collect()
                    } else {
                        entries
                            .iter()
                            .map(|entry| {
                                if *entry == r_core::object::NA_INTEGER {
                                    "NA".to_string()
                                } else {
                                    entry.to_string()
                                }
                            })
                            .collect()
                    };
                let interned: Vec<_> = values
                    .iter()
                    .map(|text| interner.intern_string(text))
                    .collect();
                heap.alloc(RObject::String(interned))
            }
            _ => v,
        };
        Some(resolved)
    } else {
        None
    };

    if let Some(val) = found {
        return Ok(val);
    }
    if do_null {
        return Ok(ValueId::NIL);
    }
    let extent = if let Some((nr, nc)) =
        super::super::dataframe::data_frame_shape(heap, interner, x)
    {
        if rows { nr } else { nc }
    } else if let Some(dim) = get_attrib(heap, interner, x, "dim") {
        let idx = if rows { 0 } else { 1 };
        match heap.object(dim) {
            Some(RObject::Integer(dims)) => dims.get(idx).copied().unwrap_or(0).max(0) as usize,
            Some(RObject::Real(dims)) => dims.get(idx).copied().unwrap_or(0.0).max(0.0) as usize,
            _ => 0,
        }
    } else {
        0
    };
    if extent == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let interned: Vec<_> = (1..=extent)
        .map(|i| interner.intern_string(&format!("{prefix}{i}")))
        .collect();
    Ok(heap.alloc(RObject::String(interned)))
}

/// Replace one margin, retaining the other margins and dimension labels.
pub fn rowcolnames_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    rows: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    if rows && data_frame_shape(heap, interner, operands[0]).is_some() {
        return dataframe::set_row_names(heap, interner, operands[0], operands[1], caller_env);
    }
    // colnames<- on a data.frame writes the names attribute exactly as
    // GNU's synchronization discipline arranges — the frame's column
    // labels live in names alone, dimnames never materializing.
    if !rows && data_frame_shape(heap, interner, operands[0]).is_some() {
        if matches!(heap.object(operands[1]), Some(RObject::Nil)) {
            return copy_with_attrib(heap, interner, operands[0], "names", ValueId::NIL)
                .map_err(RSignal::from);
        }
        let texts = if matches!(heap.object(operands[1]), Some(RObject::String(_))) {
            None
        } else {
            Some(strings_of_value(heap, interner, operands[1]).map_err(RSignal::from)?)
        };
        let value = match texts {
            Some(texts) => heap.alloc(RObject::String(texts)),
            None => operands[1],
        };
        return copy_with_attrib(heap, interner, operands[0], "names", value)
            .map_err(RSignal::from);
    }
    let index = usize::from(!rows);
    let existing = get_attrib(heap, interner, operands[0], "dimnames");
    if existing.is_none() && operands[1] == ValueId::NIL {
        return Ok(operands[0]);
    }
    let rank = get_attrib(heap, interner, operands[0], "dim")
        .and_then(|dim| vector_length(heap, dim))
        .unwrap_or(0);
    if index >= rank {
        let message = if rows {
            "attempt to set 'rownames' on an object with no dimensions"
        } else {
            "attempt to set 'colnames' on an object with less than two dimensions"
        };
        return Err(EvalError::Condition(message.to_string()).into());
    }
    let mut elements = match existing.and_then(|id| heap.object(id)) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    elements.resize(rank, ValueId::NIL);
    elements[index] = operands[1];
    let labels = existing.and_then(|id| get_attrib(heap, interner, id, "names"));
    let mut list = heap.alloc(RObject::List(elements));
    if let Some(names) = labels {
        list = copy_with_attrib(heap, interner, list, "names", names)?;
    }
    set_dimnames(heap, interner, operands[0], list, caller_env)
}

/// dim(x) <- value — GNU's dimension assignment exactly: NULL strips the
/// attribute, character/numeric inputs truncate through integer coercion,
/// NA dims and product mismatches raise the exact errors, and names plus
/// incompatible dimnames drop with the reshape.
pub fn dim_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "dim<-", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 2)?;
    // Only dim<- removes names. Direct attr(x, "dim") assignment preserves them.
    let result = dim_assign_core(heap, interner, operands[0], operands[1], caller_env)?;
    if get_attrib(heap, interner, result, "names").is_some() {
        return copy_with_attrib(heap, interner, result, "names", ValueId::NIL)
            .map_err(RSignal::from);
    }
    Ok(result)
}

pub(super) fn dim_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // NULL removes the dimension exactly as GNU.
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        let stripped =
            copy_with_attrib(heap, interner, object, "dim", ValueId::NIL).map_err(RSignal::from)?;
        let stripped = copy_with_attrib(heap, interner, stripped, "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
        return Ok(stripped);
    }
    if !matches!(heap.object(object), Some(RObject::Pairlist { .. }))
        && heap
            .object(object)
            .and_then(r_core::altrep::vector_len)
            .is_none()
    {
        return Err(EvalError::TypeError(
            "invalid first argument, must be vector (list or atomic)",
        )
        .into());
    }
    // dimgets requires an atomic vector. as.integer also accepts lists,
    // which are not valid replacements here.
    if !matches!(
        heap.object(value),
        Some(
            RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Real(_)
                | RObject::String(_)
                | RObject::Complex(_)
                | RObject::Raw(_)
                | RObject::Altrep(_)
        )
    ) {
        return Err(EvalError::TypeError("invalid second argument, must be vector or NULL").into());
    }
    let dim = coerce_integer(heap, interner, value, caller_env)?;
    let Some(RObject::Integer(dims)) = heap.object(dim) else {
        return Err(EvalError::TypeError("invalid second argument, must be vector or NULL").into());
    };
    if dims.is_empty() {
        return Err(EvalError::TypeError("'dim' cannot be of length 0").into());
    }
    if dims.contains(&r_core::object::NA_INTEGER) {
        return Err(EvalError::TypeError("the dims contain missing values").into());
    }
    if dims.iter().any(|d| *d < 0) {
        return Err(EvalError::TypeError("the dims contain negative values").into());
    }
    // R_XLEN_T_MAX is 2^52. A zero extent makes the entire array empty,
    // including when the product of earlier dimensions would overflow.
    let product = if dims.contains(&0) {
        0
    } else {
        dims.iter()
            .try_fold(1i64, |n, &d| {
                n.checked_mul(i64::from(d)).filter(|&size| size <= 1 << 52)
            })
            .ok_or(EvalError::TypeError("too many elements specified"))?
    };
    let length = names_target_length(heap, object)? as i64;
    if product != length {
        return Err(EvalError::Condition(format!(
            "dims [product {}] do not match the length of object [{}]",
            product, length
        ))
        .into());
    }
    let mut dim_obj = dim;
    let result = if get_attrib(heap, interner, object, "dimnames").is_some() {
        copy_with_attrib(heap, interner, object, "dimnames", ValueId::NIL).map_err(RSignal::from)?
    } else {
        object
    };
    // GNU stores the dimension as a vector object rather than stripping
    // its metadata: names(dim(x)) therefore survives dim<- and aperm can
    // permute those names later. Coercion still rebuilds the integer
    // payload, so carry the names attribute explicitly.
    if let Some(dim_names) = get_attrib(heap, interner, value, "names") {
        dim_obj =
            copy_with_attrib(heap, interner, dim_obj, "names", dim_names).map_err(RSignal::from)?;
    }
    copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn tsp_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // tsp<- coerces its value to double exactly as GNU's time
    // series parameter discipline; NULL removes the attribute.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    if matches!(heap.object(operands[1]), Some(RObject::Nil)) || operands[1] == ValueId::NIL {
        let mut out = remove_attrib(heap, interner, operands[0], "tsp").map_err(RSignal::from)?;
        if let Some(cls) = get_attrib(heap, interner, out, "class")
            && let Some(RObject::String(names)) = heap.object(cls).cloned()
        {
            let kept: Vec<_> = names
                .into_iter()
                .filter(|s| {
                    let t = interner.string_text(*s);
                    t != "ts" && t != "mts"
                })
                .collect();
            if kept.is_empty() {
                out = remove_attrib(heap, interner, out, "class").map_err(RSignal::from)?;
            } else {
                let new_cls = heap.alloc(RObject::String(kept));
                out = copy_with_attrib(heap, interner, out, "class", new_cls)
                    .map_err(RSignal::from)?;
            }
        }
        return Ok(out);
    }
    assign_time_parameters(heap, interner, operands[0], operands[1])
}

/// GNU checks the duration in time units, not in observations. The
/// frequency may be fractional and the first dimension counts matrix rows.
pub(super) fn assign_time_parameters(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    value: ValueId,
) -> EvalResult {
    let invalid = EvalError::TypeError("'tsp' attribute must be numeric of length three");
    let params = match heap.object(value) {
        Some(RObject::Real(v)) if v.len() == 3 => v.clone(),
        Some(RObject::Integer(v)) if v.len() == 3 && !is_factor(heap, interner, value) => v
            .iter()
            .map(|&n| {
                if n == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    f64::from(n)
                }
            })
            .collect(),
        _ => return Err(invalid.into()),
    };
    let frequency = params[2];
    if frequency <= 0.0 {
        return Err(EvalError::TypeError("invalid time series parameters specified (0)").into());
    }
    let rows = dataframe::data_frame_column_rows(heap, interner, target);
    if rows == 0 {
        return Err(EvalError::TypeError("cannot assign 'tsp' to zero-length vector").into());
    }
    let eps = lookup_option(heap, interner, "ts.eps")
        .and_then(|id| first_real(heap, id).ok())
        .unwrap_or(1e-5);
    if (params[1] - params[0] - (rows - 1) as f64 / frequency).abs() > eps {
        return Err(EvalError::TypeError("invalid time series parameters specified (1)").into());
    }
    let coerced = heap.alloc(RObject::Real(params));
    copy_with_attrib(heap, interner, target, "tsp", coerced).map_err(RSignal::from)
}
