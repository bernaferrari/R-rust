use super::super::*;
use super::array::{dim_vector_usize, dimnames_vector_parts};
use super::call::{index_source, is_missing_arg, prepare_first_operand};

/// GNU `[[` control-argument preparation: the first tagged `exact` and
/// `drop` arguments leave the subscript chain exactly as ExtractExactArg
/// and ExtractDropArg arrange. Every remaining argument is evaluated in
/// call order, with missing actuals preserved so the index path can
/// raise GNU's missing-subscript error rather than the generic empty-
/// argument diagnostic.
struct PreparedExtractCall {
    subscripts: Vec<ValueId>,
    pok: i32,
}

fn extract_tag_name<'a>(
    heap: &Heap,
    interner: &'a SymbolInterner,
    tag: ValueId,
) -> Option<&'a str> {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name)),
        _ => None,
    }
}

fn eval_extract_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    let value = eval(heap, interner, expr, caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    materialize_operand(heap, value)
}

fn prepare_extract_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<PreparedExtractCall, RSignal> {
    let mut subscripts = Vec::new();
    let mut exact = 1i32;
    let mut exact_seen = false;
    let mut drop_seen = false;
    let mut cursor = args;
    let mut is_first = true;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        if !is_first {
            let tag_name = extract_tag_name(heap, interner, tag);
            if tag_name == Some("exact") && !exact_seen {
                exact_seen = true;
                if is_missing_arg(heap, interner, car) {
                    exact = r_core::object::NA_INTEGER;
                } else {
                    let value = eval_extract_operand(heap, interner, car, caller_env)?;
                    // A literal NULL exact control is the absent control in
                    // GNU's ExtractExactArg rule, restoring the default.
                    exact = if value == ValueId::NIL
                        || matches!(heap.object(value), Some(RObject::Nil))
                    {
                        1
                    } else {
                        coercion::scalar_as_logical(heap, interner, value)
                    };
                }
            } else if tag_name == Some("drop") && !drop_seen {
                drop_seen = true;
                if !is_missing_arg(heap, interner, car) {
                    // `[[` accepts and evaluates drop, although extraction of
                    // exactly one element never uses the flag. Evaluation is
                    // still observable, so keep it in the argument list.
                    let _ = eval_extract_operand(heap, interner, car, caller_env)?;
                }
            } else if is_missing_arg(heap, interner, car) {
                subscripts.push(ValueId::MISSING);
            } else {
                subscripts.push(eval_extract_operand(heap, interner, car, caller_env)?);
            }
        }
        is_first = false;
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let pok = if exact == r_core::object::NA_INTEGER {
        -1
    } else if exact == 0 {
        1
    } else {
        0
    };
    Ok(PreparedExtractCall { subscripts, pok })
}

pub(in crate::primitives) fn extraction_type_name(object: Option<&RObject>) -> &'static str {
    match object {
        Some(RObject::Nil) | None => "NULL",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::Primitive(id)) => id.type_name(),
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::External(_)) => "externalptr",
        _ => "unknown",
    }
}

fn pairlist_cell_count(heap: &Heap, mut value: ValueId) -> usize {
    let mut count = 0usize;
    let mut seen = std::collections::HashSet::new();
    while value != ValueId::NIL && seen.insert(value) {
        match heap.object(value) {
            Some(RObject::Pairlist { cdr, .. }) => {
                count += 1;
                value = *cdr;
            }
            _ => break,
        }
    }
    count
}

/// Length of the object in the shape GNU's LENGTH macro exposes to the
/// subscript validator. Non-vector invalid subscripts still have length one,
/// so their type error wins over the zero-length validator.
fn subscript_object_length(heap: &Heap, value: ValueId) -> usize {
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        return 0;
    }
    if let Some(length) = vector_length(heap, value) {
        return length;
    }
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        return pairlist_cell_count(heap, value);
    }
    1
}

fn extraction_length(heap: &Heap, value: ValueId) -> usize {
    if let Some(length) = vector_length(heap, value) {
        return length;
    }
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        return pairlist_cell_count(heap, value);
    }
    0
}

fn extraction_names(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    // Pairlist and call names live on the cell tags (GNU's getAttrib
    // synthesizes them from TAG), not in a names attribute.
    if matches!(
        heap.object(value),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        let mut names = Vec::new();
        let mut cursor = value;
        while let Some(RObject::Pairlist { tag, cdr, .. } | RObject::Language { tag, cdr, .. }) =
            heap.object(cursor)
        {
            names.push(match heap.object(*tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            cursor = *cdr;
        }
        if names.iter().any(|n| !n.is_empty()) {
            return names;
        }
    }
    get_attrib(heap, interner, value, "names")
        .or_else(|| {
            let dim = get_attrib(heap, interner, value, "dim")?;
            if dim_vector_usize(heap, dim).len() != 1 {
                return None;
            }
            let dimnames = get_attrib(heap, interner, value, "dimnames")?;
            dimnames_vector_parts(heap, dimnames)
                .first()
                .copied()
                .filter(|id| *id != ValueId::NIL)
        })
        .map(|names| string_vec(heap, interner, names))
        .unwrap_or_default()
}

fn is_na_string_text(text: &str) -> bool {
    text == "\0NA"
}

fn invalid_negative_or_less_real(value: f64) -> RSignal {
    let message = if value <= -1.0 {
        "invalid negative subscript in get1index <real>"
    } else {
        "attempt to select less than one element in get1index <real>"
    };
    EvalError::TypeError(message).into()
}

/// GNU integerOneIndex exactly, including the length-two negative-index
/// exception that lets x[[-1]] or x[[-2]] select the one surviving element.
fn integer_one_index(index: i32, len: usize) -> Result<i64, RSignal> {
    if index > 0 {
        return Ok(i64::from(index) - 1);
    }
    if index == 0 || len < 2 {
        return Err(EvalError::TypeError(
            "attempt to select less than one element in integerOneIndex",
        )
        .into());
    }
    if len == 2 && index > -3 {
        return Ok(i64::from(2 + index));
    }
    Err(EvalError::TypeError("attempt to select more than one element in integerOneIndex").into())
}

struct OneIndexTarget<'a> {
    names: &'a [String],
    len: usize,
    pok: i32,
    recursive_position: Option<usize>,
}

/// GNU get1index for the `[[` operator. The return is zero-based; negative
/// values are the no-match/ambiguous-match sentinels the caller interprets
/// according to the extracted object's type.
fn gnu_get1index(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    subscript: ValueId,
    target: &OneIndexTarget<'_>,
    caller_env: ValueId,
) -> Result<i64, RSignal> {
    let OneIndexTarget {
        names,
        len,
        pok,
        recursive_position,
    } = *target;
    if subscript == ValueId::MISSING {
        return Err(super::super::subassign::signal_missing_subscript_error(
            heap,
            interner,
            ValueId::NIL,
            caller_env,
        ));
    }
    let subscript_len = subscript_object_length(heap, subscript);
    let position = match recursive_position {
        Some(position) => {
            if position >= subscript_len {
                return Err(EvalError::Condition(
                    "internal error in use of recursive indexing".to_string(),
                )
                .into());
            }
            position
        }
        None => {
            if subscript_len > 1 {
                return Err(EvalError::TypeError(
                    "attempt to select more than one element in get1index",
                )
                .into());
            }
            if subscript_len == 0 {
                return Err(EvalError::TypeError(
                    "attempt to select less than one element in get1index",
                )
                .into());
            }
            0
        }
    };

    match heap.object(subscript) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            let index = values
                .get(position)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER);
            if index == r_core::object::NA_INTEGER {
                Ok(-1)
            } else {
                integer_one_index(index, len)
            }
        }
        Some(RObject::Real(values)) => {
            let value = values.get(position).copied().unwrap_or(f64::NAN);
            if value.is_nan() {
                return Ok(-1);
            }
            if value >= 1.0 {
                if value.is_finite() {
                    return Ok((value - 1.0) as i64);
                }
                return Ok(-1);
            }
            if value > -1.0 || len < 2 {
                return Err(invalid_negative_or_less_real(value));
            }
            if len == 2 && value > -3.0 {
                // GNU truncates the real before adding the length-two bias.
                return Ok(2 + value as i64);
            }
            Err(invalid_negative_or_less_real(value))
        }
        Some(RObject::String(values)) => {
            let Some(encoded) = values.get(position).copied() else {
                return Err(EvalError::Condition(
                    "internal error in use of recursive indexing".to_string(),
                )
                .into());
            };
            let key = interner.string_text(encoded).to_string();
            // NA matches nothing, and the empty string is documented as
            // "no name": neither can ever match, even when a malformed or
            // deliberately empty name exists on the object.
            if is_na_string_text(&key) || key.is_empty() {
                return Ok(-1);
            }
            let mut index = -1i64;
            for (i, name) in names.iter().enumerate() {
                if !is_na_string_text(name) && name == &key {
                    index = i as i64;
                    break;
                }
            }
            if pok != 0 && index < 0 {
                for (i, name) in names.iter().enumerate() {
                    if is_na_string_text(name) || !name.starts_with(&key) {
                        continue;
                    }
                    if index == -1 {
                        index = i as i64;
                        if pok == -1 {
                            let warning = format!("partial match of '{}' to '{}'", key, name);
                            signal_warning(heap, interner, &warning, caller_env)?;
                        }
                    } else {
                        index = -2;
                        if pok == -1 {
                            let warning =
                                format!("further partial match of '{}' to '{}'", key, name);
                            signal_warning(heap, interner, &warning, caller_env)?;
                        }
                        break;
                    }
                }
            }
            Ok(index)
        }
        Some(RObject::Symbol { name, .. }) => {
            let key = interner.symbol_name(*name).to_string();
            for (i, candidate) in names.iter().enumerate() {
                if !is_na_string_text(candidate) && candidate == &key {
                    return Ok(i as i64);
                }
            }
            Ok(-1)
        }
        object => Err(EvalError::Condition(format!(
            "invalid subscript type '{}'",
            extraction_type_name(object)
        ))
        .into()),
    }
}

fn is_recursive_extract_container(heap: &Heap, value: ValueId) -> bool {
    matches!(
        heap.object(value),
        Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
    )
}

fn is_vector_index_container(heap: &Heap, value: ValueId) -> bool {
    matches!(
        heap.object(value),
        Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
    )
}

pub(in crate::primitives) fn extract_element_at(
    heap: &mut Heap,
    source: ValueId,
    position: usize,
) -> EvalResult {
    if let Some(&RObject::Language { car, cdr, .. }) = heap.object(source) {
        if position == 0 {
            return Ok(car);
        }
        let mut cursor = cdr;
        for _ in 1..position {
            match heap.object(cursor) {
                Some(RObject::Pairlist { cdr: next, .. }) => cursor = *next,
                _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
            }
        }
        return match heap.object(cursor) {
            Some(RObject::Pairlist { car, .. }) => Ok(*car),
            _ => Err(EvalError::TypeError("subscript out of bounds").into()),
        };
    }
    macro_rules! extract_scalar {
        ($variant:ident) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    if position >= values.len() {
                        return Err(EvalError::TypeError("subscript out of bounds").into());
                    }
                    return Ok(heap.alloc(RObject::$variant(vec![values[position]])));
                }
                _ => {}
            }
        };
    }
    if let Some(RObject::Altrep(provider)) = heap.object(source) {
        let value = provider
            .elt_int(position)
            .ok_or(EvalError::TypeError("subscript out of bounds"))?;
        return Ok(heap.alloc(RObject::Integer(vec![value])));
    }
    extract_scalar!(Logical);
    extract_scalar!(Integer);
    extract_scalar!(Real);
    extract_scalar!(Raw);
    extract_scalar!(Complex);
    match heap.object(source) {
        Some(RObject::String(values)) => {
            if position >= values.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(heap.alloc(RObject::String(vec![values[position]])))
        }
        Some(RObject::Expression(items)) => {
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::List(items)) => {
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::Pairlist { .. }) => {
            let mut cursor = source;
            for _ in 0..position {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr: next, .. }) => cursor = *next,
                    _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, .. }) => Ok(*car),
                _ => Err(EvalError::TypeError("subscript out of bounds").into()),
            }
        }
        object => Err(EvalError::Condition(format!(
            "object of type '{}' is not subsettable",
            extraction_type_name(object)
        ))
        .into()),
    }
}

struct VectorExtractStep {
    subscript: ValueId,
    pok: i32,
    recursive_position: Option<usize>,
}

/// One non-recursive vector extraction level: resolve the scalar index,
/// apply the atomic-versus-recursive no-match rule, and unbox exactly one
/// element.
fn extract_vector_level(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    step: &VectorExtractStep,
    caller_env: ValueId,
) -> EvalResult {
    let len = extraction_length(heap, source);
    let names = extraction_names(heap, interner, source);
    let target = OneIndexTarget {
        names: &names,
        len,
        pok: step.pok,
        recursive_position: step.recursive_position,
    };
    let offset = gnu_get1index(heap, interner, step.subscript, &target, caller_env)?;
    if offset < 0 || offset as usize >= len {
        if offset < 0 && is_recursive_extract_container(heap, source) {
            return Ok(ValueId::NIL);
        }
        return Err(EvalError::TypeError("subscript out of bounds").into());
    }
    extract_element_at(heap, source, offset as usize)
}

/// Resolve an intermediate component of [[ or [[<-. Only the final
/// component may select a missing name or grow the target.
pub(in crate::primitives) fn recursive_index_step(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    current: ValueId,
    subscript: ValueId,
    position: usize,
    pok: i32,
    caller_env: ValueId,
) -> EvalResult {
    if !is_vector_index_container(heap, current) {
        if position == 0 {
            return Err(EvalError::TypeError(
                "attempt to select more than one element in vectorIndex",
            )
            .into());
        }
        return Err(EvalError::Condition(format!(
            "recursive indexing failed at level {}\n",
            position + 1
        ))
        .into());
    }
    let len = extraction_length(heap, current);
    let names = extraction_names(heap, interner, current);
    let target = OneIndexTarget {
        names: &names,
        len,
        pok,
        recursive_position: Some(position),
    };
    let offset = gnu_get1index(heap, interner, subscript, &target, caller_env)?;
    if offset < 0 || offset as usize >= len {
        return Err(
            EvalError::Condition(format!("no such index at level {}\n", position + 1)).into(),
        );
    }
    extract_element_at(heap, current, offset as usize)
}

/// GNU's vectorIndex recursion: for a multi-element subscript, all but the
/// final element descend through recursive containers; only the final
/// position enjoys the ordinary atomic/list no-match rules.
fn extract_vector_indexed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    subscript: ValueId,
    pok: i32,
    caller_env: ValueId,
) -> EvalResult {
    let index_len = subscript_object_length(heap, subscript);
    if index_len <= 1 {
        let step = VectorExtractStep {
            subscript,
            pok,
            recursive_position: None,
        };
        return extract_vector_level(heap, interner, source, &step, caller_env);
    }
    let mut current = source;
    for position in 0..index_len - 1 {
        current = recursive_index_step(
            heap, interner, current, subscript, position, pok, caller_env,
        )?;
    }
    let step = VectorExtractStep {
        subscript,
        pok,
        recursive_position: Some(index_len - 1),
    };
    extract_vector_level(heap, interner, current, &step, caller_env)
}

fn dimnames_margin_strings(
    heap: &Heap,
    interner: &SymbolInterner,
    dimnames: Option<ValueId>,
    margin: usize,
) -> Vec<String> {
    let Some(dimnames) = dimnames else {
        return Vec::new();
    };
    dimnames_vector_parts(heap, dimnames)
        .get(margin)
        .copied()
        .filter(|part| *part != ValueId::NIL)
        .map(|part| string_vec(heap, interner, part))
        .unwrap_or_default()
}

/// Both [[ and [[<- resolve margins in argument order. They differ in
/// how they report an out-of-range coordinate.
pub(in crate::primitives) fn array_element_offset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    subscripts: &[ValueId],
    dims: &[usize],
    pok: i32,
    caller_env: ValueId,
) -> Result<Option<usize>, RSignal> {
    debug_assert_eq!(subscripts.len(), dims.len());
    let dimnames = get_attrib(heap, interner, source, "dimnames");
    let mut stride = 1usize;
    let mut linear = 0usize;
    for (margin, subscript) in subscripts.iter().enumerate() {
        let names = dimnames_margin_strings(heap, interner, dimnames, margin);
        let one_target = OneIndexTarget {
            names: &names,
            len: dims[margin],
            pok,
            recursive_position: None,
        };
        let offset = gnu_get1index(heap, interner, *subscript, &one_target, caller_env)?;
        if offset < 0 || offset as usize >= dims[margin] {
            return Ok(None);
        }
        let extent = stride
            .checked_mul(dims[margin])
            .ok_or(EvalError::TypeError("array is too large"))?;
        // offset < dims[margin] and linear < stride.
        linear += stride * offset as usize;
        stride = extent;
    }
    Ok(Some(linear))
}

/// Both `[.factor` and `[[.factor` restore contrasts, levels and class
/// after subsetting. Explicit drop = TRUE refactors the result afterward.
pub(super) fn finish_factor_extraction(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    result: ValueId,
) -> Result<ValueId, RSignal> {
    if !class_contains(heap, interner, source, "factor") || result == ValueId::NIL {
        return Ok(result);
    }
    let mut result = result;
    for name in ["contrasts", "levels", "class"] {
        if let Some(value) = get_attrib(heap, interner, source, name)
            && get_attrib(heap, interner, result, name) != Some(value)
        {
            result =
                copy_with_attrib(heap, interner, result, name, value).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

pub fn extract_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    extract_primitive_with_dispatch(heap, interner, args, caller_env, true)
}

pub fn extract_primitive_with_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    dispatch: bool,
) -> EvalResult {
    // GNU's internal genericity exactly — classed objects dispatch their
    // `[[.class` method for `[[` while `.subset2` bypasses S3/S4 dispatch.
    let (prepared_source, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    if dispatch {
        if let Some(result) = s4::dispatch_primitive(
            heap,
            interner,
            PrimitiveId::EXTRACT,
            prepared_source,
            args,
            caller_env,
        )? {
            return Ok(result);
        }
        let raw = raw_args(heap, args);
        if raw.len() >= 2
            && let Some(dispatched) =
                extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[[.")?
        {
            return Ok(dispatched);
        }
    }

    let prepared = prepare_extract_call(heap, interner, args, caller_env)?;
    if heap.is_dots(prepared_source) {
        return Err(EvalError::TypeError("object of type '...' is not subsettable").into());
    }
    let source = index_source(heap, prepared_source)?;
    let nsubs = prepared.subscripts.len();
    if nsubs == 0 {
        return Err(EvalError::Condition("no index specified".to_string()).into());
    }

    // GNU's NULL leniency exactly — except for a genuinely missing first
    // subscript, every subscript shape of NULL answers NULL before the
    // dimensionality check is consulted.
    if source == ValueId::NIL || matches!(heap.object(source), Some(RObject::Nil)) {
        if prepared.subscripts.first().copied() == Some(ValueId::MISSING) {
            return Err(super::super::subassign::signal_missing_subscript_error(
                heap,
                interner,
                ValueId::NIL,
                caller_env,
            ));
        }
        return Ok(ValueId::NIL);
    }

    let dims: Vec<usize> = match get_attrib(heap, interner, source, "dim") {
        Some(dim) => dim_vector_usize(heap, dim),
        None => Vec::new(),
    };
    if nsubs > 1 && nsubs != dims.len() {
        return Err(EvalError::TypeError("incorrect number of subscripts").into());
    }

    // Formal classes can extend environments using a separate data slot.
    // An ordinary S4 shell has no data part for the default [[ method.
    let source = if matches!(heap.object(source), Some(RObject::S4Object)) {
        get_attrib(heap, interner, source, ".Data")
            .filter(|&id| id != ValueId::NIL)
            .or_else(|| get_attrib(heap, interner, source, ".xData"))
            .filter(|&id| id != ValueId::NIL)
            .ok_or_else(|| {
                EvalError::TypeError(if s4::has_s4_marker(heap, interner, source) {
                    "this S4 class is not subsettable"
                } else {
                    "this object class is not subsettable"
                })
            })?
    } else {
        source
    };

    // GNU's environment extraction exactly — the exact binding answering
    // from the frame alone, no inherited lookup, a string singleton the
    // only valid subscript exactly as subscript.c arranges.
    if matches!(heap.object(source), Some(RObject::Environment { .. }))
        || source == ValueId::EMPTY_ENV
    {
        if nsubs != 1 {
            return Err(
                EvalError::TypeError("wrong arguments for subsetting an environment").into(),
            );
        }
        let key = match heap.object(prepared.subscripts[0]) {
            Some(RObject::String(values)) if values.len() == 1 => {
                interner.string_text(values[0]).to_string()
            }
            _ => {
                return Err(
                    EvalError::TypeError("wrong arguments for subsetting an environment").into(),
                );
            }
        };
        if key.is_empty() {
            return Err(EvalError::Condition(
                "attempt to use zero-length variable name".to_string(),
            )
            .into());
        }
        if source == ValueId::EMPTY_ENV {
            return Ok(ValueId::NIL);
        }
        let sym = interner.intern_symbol(&key);
        return match r_core::env::lookup_in_frame(heap, source, sym) {
            Some(binding) => environment::extracted_binding(heap, interner, binding, caller_env),
            None => Ok(ValueId::NIL),
        };
    }

    let subsettable = matches!(
        heap.object(source),
        Some(RObject::Logical(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Real(_))
            | Some(RObject::Complex(_))
            | Some(RObject::String(_))
            | Some(RObject::Raw(_))
            | Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
            | Some(RObject::Altrep(_))
    );
    if !subsettable {
        return Err(EvalError::Condition(format!(
            "object of type '{}' is not subsettable",
            extraction_type_name(heap.object(source))
        ))
        .into());
    }

    if prepared.subscripts.contains(&ValueId::MISSING) {
        return Err(super::super::subassign::signal_missing_subscript_error(
            heap, interner, source, caller_env,
        ));
    }

    let result = if nsubs == 1 {
        extract_vector_indexed(
            heap,
            interner,
            source,
            prepared.subscripts[0],
            prepared.pok,
            caller_env,
        )?
    } else {
        let offset = array_element_offset(
            heap,
            interner,
            source,
            &prepared.subscripts,
            &dims,
            prepared.pok,
            caller_env,
        )?
        .ok_or(EvalError::TypeError("subscript out of bounds"))?;
        extract_element_at(heap, source, offset)?
    };
    finish_factor_extraction(heap, interner, source, result)
}
