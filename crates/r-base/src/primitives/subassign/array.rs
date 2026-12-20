use super::super::coercion::copy_shallow_attributes;
use super::super::*;
use super::helpers::{incompatible_assignment, promoted_container};
use super::s3_dispatch::{Replacement, dispatch_replacement};

pub(super) fn missing_subscript_arg(heap: &Heap, interner: &SymbolInterner, raw: ValueId) -> bool {
    raw == ValueId::MISSING
        || matches!(heap.object(raw), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
}

pub(super) fn array_dimensions(
    heap: &Heap,
    interner: &SymbolInterner,
    object: ValueId,
) -> Option<Vec<usize>> {
    get_attrib(heap, interner, object, "dim").and_then(|id| match heap.object(id) {
        Some(RObject::Integer(d)) if !d.is_empty() => {
            Some(d.iter().map(|v| (*v).max(0) as usize).collect())
        }
        _ => None,
    })
}

/// Evaluate one array margin for `[<-` exactly as the former direct
/// assignment fast path arranged: blank selects the extent, logicals recycle,
/// negative numerics exclude, positive numerics select, and character indices
/// resolve through that margin's dimnames.
pub(super) const NA_ASSIGNMENT: &str = "NAs are not allowed in subscripted assignments";

pub(super) fn check_negative_subscripts(indices: &[i32]) -> Result<(), EvalError> {
    if indices
        .iter()
        .any(|&v| v > 0 || v == r_core::object::NA_INTEGER)
    {
        return Err(EvalError::TypeError(
            "only 0's may be mixed with negative subscripts",
        ));
    }
    Ok(())
}

// GNU arraySubscript reports the array, one-based margin, and offending
// index on the condition. Numeric subscripts carry a double maximum.
pub(in crate::primitives) fn array_bounds_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    margin: usize,
    index: RObject,
    caller_env: ValueId,
) -> RSignal {
    const MESSAGE: &str = "subscript out of bounds";
    let error = EvalError::TypeError(MESSAGE);
    if r_core::apply::has_condition_handlers(heap) {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(MESSAGE)]));
        let subscript = heap.alloc(RObject::Integer(vec![margin as i32 + 1]));
        let index = heap.alloc(index);
        let call = heap.eval.primitive_call;
        let condition = heap.alloc(RObject::List(vec![message, call, object, subscript, index]));
        let names = heap.alloc(RObject::String(
            ["message", "call", "object", "subscript", "index"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let classes = heap.alloc(RObject::String(
            ["subscriptOutOfBoundsError", "error", "condition"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let result = copy_with_attrib(heap, interner, condition, "names", names)
            .and_then(|cond| copy_with_attrib(heap, interner, cond, "class", classes))
            .map_err(RSignal::from)
            .and_then(|cond| r_core::apply::signal_condition(heap, interner, cond, caller_env));
        if let Err(signal) = result {
            return signal;
        }
        heap.conditions.error_signaled = true;
    }
    error.into()
}

pub(in crate::primitives) fn signal_missing_subscript_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    caller_env: ValueId,
) -> RSignal {
    const MESSAGE: &str = "missing subscript";
    let error = EvalError::TypeError(MESSAGE);
    if r_core::apply::has_condition_handlers(heap) {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(MESSAGE)]));
        let call = heap.eval.primitive_call;
        let condition = heap.alloc(RObject::List(vec![message, call, object]));
        let names = heap.alloc(RObject::String(
            ["message", "call", "object"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let classes = heap.alloc(RObject::String(
            ["MissingSubscriptError", "error", "condition"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let result = copy_with_attrib(heap, interner, condition, "names", names)
            .and_then(|cond| copy_with_attrib(heap, interner, cond, "class", classes))
            .map_err(RSignal::from)
            .and_then(|cond| r_core::apply::signal_condition(heap, interner, cond, caller_env));
        if let Err(signal) = result {
            return signal;
        }
        heap.conditions.error_signaled = true;
    }
    error.into()
}

fn resolve_array_margin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: ValueId,
    object: ValueId,
    margin: usize,
    dims: &[usize],
    caller_env: ValueId,
) -> Result<Vec<Option<usize>>, RSignal> {
    let extent = dims[margin];
    if missing_subscript_arg(heap, interner, raw) {
        return Ok((0..extent).map(Some).collect());
    }
    let evaluated = eval(heap, interner, raw, caller_env)?;
    let index = force_if_promise(heap, interner, evaluated)?;
    let index = materialize_operand(heap, index)?;
    match heap.object(index) {
        Some(RObject::Logical(flags)) => {
            if flags.is_empty() {
                return Ok(Vec::new());
            }
            if flags.len() > extent {
                return Err(EvalError::TypeError("(subscript) logical subscript too long").into());
            }
            Ok((0..extent)
                .filter_map(|i| match flags[i % flags.len()] {
                    0 => None,
                    r_core::object::NA_INTEGER => Some(None),
                    _ => Some(Some(i)),
                })
                .collect())
        }
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) => {
            let ints: Vec<i32> = match heap.object(index) {
                Some(RObject::Integer(v)) => v.clone(),
                Some(RObject::Real(v)) => v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            *x as i32
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            if ints
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                check_negative_subscripts(&ints)?;
                let excluded: Vec<usize> = ints
                    .iter()
                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                    .map(|v| (-*v - 1) as usize)
                    .collect();
                Ok((0..extent)
                    .filter(|i| !excluded.contains(i))
                    .map(Some)
                    .collect())
            } else {
                // GNU's arraySubscript: a positive index past the extent is
                // an error for matrix/array replacement, never an extension.
                if let Some(&maximum) = ints.iter().max()
                    && i64::from(maximum) > extent as i64
                {
                    return Err(array_bounds_error(
                        heap,
                        interner,
                        object,
                        margin,
                        RObject::Real(vec![f64::from(maximum)]),
                        caller_env,
                    ));
                }
                Ok(ints
                    .iter()
                    .filter(|v| **v != 0)
                    .map(|&v| (v != r_core::object::NA_INTEGER).then(|| (v - 1) as usize))
                    .collect())
            }
        }
        Some(RObject::String(vals)) => {
            let Some(dimnames) = get_attrib(heap, interner, object, "dimnames") else {
                return Err(EvalError::TypeError("no 'dimnames' attribute for array").into());
            };
            let names = match heap.object(dimnames) {
                Some(RObject::List(parts)) => parts.get(margin).and_then(|&id| heap.object(id)),
                _ => None,
            };
            let names = match names {
                Some(RObject::String(values)) => values.as_slice(),
                _ => &[],
            };
            let mut positions = Vec::with_capacity(vals.len());
            for &target in vals {
                let Some(pos) = names
                    .iter()
                    .position(|&name| interner.string_text(name) == interner.string_text(target))
                else {
                    return Err(array_bounds_error(
                        heap,
                        interner,
                        object,
                        margin,
                        RObject::String(vec![target]),
                        caller_env,
                    ));
                };
                positions.push(Some(pos));
            }
            Ok(positions)
        }
        _ => Err(EvalError::TypeError("unsupported array subscript").into()),
    }
}

/// Multi-margin array replacement shared by the primitive `[<-` and the
/// complex-assignment desugar. The Cartesian target set enumerates with the
/// first margin fastest — column-major storage order — and then flows through
/// the ordinary typed replacement core so coercion, recycling, extension and
/// attribute preservation stay in one place.
fn array_margin_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index_args: &[ValueId],
    value_expr: ValueId,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(dims) = array_dimensions(heap, interner, object) else {
        return Ok(None);
    };
    if dims.len() != index_args.len() {
        return Ok(None);
    }
    let mut margins = Vec::with_capacity(dims.len());
    for (margin, &raw) in index_args.iter().enumerate() {
        margins.push(resolve_array_margin(
            heap, interner, raw, object, margin, &dims, caller_env,
        )?);
    }
    let value = eval(heap, interner, value_expr, caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    let combinations = margins
        .iter()
        .try_fold(1usize, |count, margin| count.checked_mul(margin.len()))
        .ok_or(EvalError::TypeError("too many replacement indices"))?;

    // MatrixAssign rejects NA before checking recycling. ArrayAssign
    // checks the full Cartesian extent first, including NA positions.
    // MatrixAssign and ArrayAssign check the RHS vector extent
    // before type promotion. Non-vectors cannot supply a recycling
    // length, even when length() would report one (e.g. a closure).
    let n = heap.object(value).and_then(r_core::altrep::vector_len);
    let ambiguous = !matches!(n, Some(0 | 1)) && margins.iter().any(|m| m.contains(&None));
    if dims.len() == 2 && ambiguous {
        return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
    }
    if combinations != 0 && n == Some(0) {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    if combinations != 0 && !n.is_some_and(|length| combinations.is_multiple_of(length)) {
        return Err(EvalError::TypeError(
            "number of items to replace is not a multiple of replacement length",
        )
        .into());
    }
    if ambiguous {
        return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
    }
    // SubassignTypeFix permits expressions, but MatrixAssign and
    // ArrayAssign have no expression write loop. An empty selection
    // returns before that loop. List targets take the expression cells.
    let rhs_expression = matches!(heap.object(value), Some(RObject::Expression(_)));
    if combinations != 0
        && (matches!(heap.object(object), Some(RObject::Expression(_)))
            || (rhs_expression && promoted_container(heap, object, value)))
    {
        if matches!(heap.object(value), Some(RObject::Raw(_))) {
            return incompatible_assignment(heap, object, value).map(Some);
        }
        let rhs = if rhs_expression { "expression" } else { "list" };
        let kind = if dims.len() == 2 { "matrix" } else { "array" };
        return Err(EvalError::Condition(format!(
            "incompatible types (from expression to {rhs}) in {kind} subset assignment"
        ))
        .into());
    }
    heap.check_allocation(combinations, size_of::<i32>())?;
    let mut flat: Vec<i32> = Vec::with_capacity(combinations);
    'cartesian: for combination in 0..combinations {
        let mut remainder = combination;
        let mut position = 0usize;
        let mut stride = 1usize;
        for margin in 0..dims.len() {
            let width = margins[margin].len().max(1);
            let choice = remainder % width;
            remainder /= width;
            let Some(index) = margins[margin][choice] else {
                continue 'cartesian;
            };
            position += index * stride;
            stride *= dims[margin];
        }
        flat.push((position + 1) as i32);
    }
    let index_obj = heap.alloc(RObject::Integer(flat));
    let replaced = subset_replace(heap, interner, object, index_obj, value, caller_env)?;
    // Array margins never extend the source. Keep the original attribute
    // order too, including tsp before class on multivariate time series.
    if !promoted_container(heap, object, replaced) {
        copy_shallow_attributes(heap, object, replaced);
    }
    Ok(Some(replaced))
}

pub fn subset_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() < 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    match dispatch_replacement(heap, interner, args, &raw, caller_env, "[<-.")? {
        Replacement::Dispatched(value) => Ok(value),
        Replacement::Default(source) => assign_evaluated(heap, interner, source, &raw, caller_env),
    }
}

/// Execute the default replacement once the S3 method chain is exhausted.
/// Keep missing indices in place, including trailing matrix margins.
pub(in crate::primitives) fn subset_assign_default(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    for &argument in raw {
        roots.protect(argument);
    }
    if raw.len() < 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }

    let object = eval(heap, interner, raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    assign_evaluated(heap, interner, object, raw, caller_env)
}

fn assign_evaluated(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    raw: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let object = materialize_operand(heap, object)?;
    roots.protect(object);

    if raw.len() > 3 {
        if object == ValueId::NIL || matches!(heap.object(object), Some(RObject::Nil)) {
            let val = eval(heap, interner, raw[raw.len() - 1], caller_env)?;
            let val = force_if_promise(heap, interner, val)?;
            if vector_length(heap, val) == Some(0) {
                return Ok(ValueId::NIL);
            }
        }
        let index_args = &raw[1..raw.len() - 1];
        if let Some(replaced) = array_margin_replacement(
            heap,
            interner,
            object,
            index_args,
            raw[raw.len() - 1],
            caller_env,
        )? {
            return Ok(replaced);
        }
        // GNU's historical wording is matrix-specific exactly for the
        // two-subscript arity mismatch; other dimension mismatches use the
        // unqualified array diagnostic.
        if index_args.len() == 2 {
            return Err(EvalError::TypeError("incorrect number of subscripts on matrix").into());
        }
        return Err(EvalError::TypeError("incorrect number of subscripts").into());
    }

    let index = if missing_subscript_arg(heap, interner, raw[1]) {
        // `x[] <- value` selects every position of x (0 positions when x is
        // zero-length so `numeric()[] <- character()` coerces without
        // erroneously selecting element 1).
        let n = vector_length(heap, object).unwrap_or(0);
        if n == 0 {
            heap.alloc(RObject::Integer(Vec::new()))
        } else {
            heap.alloc(RObject::Logical(vec![1]))
        }
    } else {
        let index = eval(heap, interner, raw[1], caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        materialize_operand(heap, index)?
    };
    roots.protect(index);
    let value = eval(heap, interner, raw[2], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    let value = materialize_operand(heap, value)?;
    subset_replace(heap, interner, object, index, value, caller_env)
}
