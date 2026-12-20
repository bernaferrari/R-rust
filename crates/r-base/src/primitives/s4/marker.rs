//! S4 marker inspection and `setS4Object` conversion.

use super::super::*;

/// GNU's setS4Object validates complete even if the flag already matches.
/// Only the first atomic element participates in its integer coercion.
fn complete_mode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<i32, RSignal> {
    let invalid = EvalError::TypeError("invalid 'complete' argument");
    let mode = match heap.object(value) {
        Some(RObject::Integer(_) | RObject::Logical(_)) => coercion::first_as_integer(heap, value),
        object => {
            let scalar = match object {
                Some(RObject::Real(v)) if !v.is_empty() => RObject::Real(vec![v[0]]),
                Some(RObject::String(v)) if !v.is_empty() => RObject::String(vec![v[0]]),
                Some(RObject::Complex(v)) if !v.is_empty() => RObject::Complex(vec![v[0]]),
                Some(RObject::Raw(v)) if !v.is_empty() => RObject::Raw(vec![v[0]]),
                _ => return Err(invalid.into()),
            };
            let roots = heap.eval.eval_roots.frame();
            let first = roots.protect(heap.alloc(scalar));
            let integer = coercion::coerce_integer(heap, interner, first, caller_env)?;
            coercion::first_as_integer(heap, integer)
        }
    };
    if mode == r_core::object::NA_INTEGER {
        return Err(invalid.into());
    }
    Ok(mode)
}

pub(in crate::primitives) fn has_s4_marker(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> bool {
    match value {
        ValueId::NIL => heap.eval.null_is_s4,
        ValueId::EMPTY_ENV => heap.eval.empty_env_is_s4,
        _ => match heap.object(value) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_is_s4(*name),
            _ => heap.get(value).is_some_and(|s| s.flags.s4()),
        },
    }
}

pub(in crate::primitives) fn set_s4_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let v = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let object = v[0];
    let flag = gnu_boolean_scalar(heap, interner, v[1])?;
    let complete = complete_mode(heap, interner, v[2], caller_env)?;
    if has_s4_marker(heap, interner, object) == flag {
        return Ok(object);
    }
    if object == ValueId::NIL {
        // GNU clears the marker before finding no S3 data in NULL.
        heap.eval.null_is_s4 = flag;
        if !flag && complete == 1 {
            return Err(EvalError::TypeError(
                "object of class \"NULL\" does not correspond to a valid S3 object",
            )
            .into());
        }
        return Ok(object);
    }
    if object == ValueId::EMPTY_ENV {
        heap.eval.empty_env_is_s4 = flag;
        return Ok(object);
    }
    if let Some(RObject::Symbol { name, .. }) = heap.object(object) {
        interner.set_symbol_s4(*name, flag);
        return Ok(object);
    }
    let recover_data = !flag && complete != 0;
    if recover_data && matches!(heap.object(object), Some(RObject::S4Object)) {
        if let Some(data) = get_attrib(heap, interner, object, ".Data")
            .or_else(|| get_attrib(heap, interner, object, ".xData"))
            && data != ValueId::NIL
            && !has_s4_marker(heap, interner, data)
        {
            return Ok(data);
        }
        if complete != 1 {
            return Ok(object);
        }
        let name = get_attrib(heap, interner, object, "class")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(labels)) => labels.first().copied(),
                _ => None,
            })
            .map_or("S4", |id| interner.string_text(id));
        let parts = r_core::diagnostic::bounded_parts(
            [
                "object of class \"",
                name,
                "\" does not correspond to a valid S3 object",
            ],
            8191,
        );
        return Err(EvalError::Condition(r_core::diagnostic::checked_message(heap, parts)?).into());
    }

    // Reference types retain their identity when duplicated. For all
    // other objects make one independent shallow copy of the payload.
    let slot = heap
        .get(object)
        .ok_or(EvalError::TypeError("invalid object"))?;
    let reference = matches!(
        &slot.body,
        RObject::Environment { .. }
            | RObject::Primitive(_)
            | RObject::External(_)
            | RObject::WeakRef { .. }
    );
    let attrib = slot.attrib;
    let result = if reference {
        object
    } else {
        heap.check_allocation(r_core::heap::payload_estimate(&slot.body), 1)?;
        let body = slot.body.clone();
        roots.protect(heap.alloc(body))
    };
    let attrib = if recover_data && attrib != ValueId::NIL {
        // Edit the attribute chain independently, so restoring .S3Class
        // never clones a second vector or a reference object's contents.
        let class = get_attrib(heap, interner, object, ".S3Class");
        if class.is_some() || get_attrib(heap, interner, object, "class").is_some() {
            let shell = roots.protect(heap.alloc(RObject::S4Object));
            heap.get_mut(shell)
                .ok_or(EvalError::TypeError("invalid object"))?
                .attrib = attrib;
            let restored = roots.protect(copy_with_attrib(
                heap,
                interner,
                shell,
                "class",
                class.unwrap_or(ValueId::NIL),
            )?);
            let restored = if class.is_some() {
                copy_with_attrib(heap, interner, restored, ".S3Class", ValueId::NIL)?
            } else {
                restored
            };
            heap.get(restored)
                .ok_or(EvalError::TypeError("invalid object"))?
                .attrib
        } else {
            attrib
        }
    } else {
        attrib
    };
    let result_slot = heap
        .get_mut(result)
        .ok_or(EvalError::TypeError("invalid object"))?;
    result_slot.attrib = attrib;
    result_slot.flags.set_s4(flag);
    Ok(result)
}
