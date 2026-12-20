//! Object `class`, `class<-`, `oldClass<-`, implicit classes, and `.class2`.

use super::super::*;

/// GNU's classgets validation for a class value about to be installed:
/// `coerce` is class<-'s R_set_class lane (non-character values coerce to
/// character); oldClass<- and attr(x, "class")<- reject them. A "factor"
/// class requires integer data.
pub(super) fn validate_class_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    value: ValueId,
    coerce: bool,
) -> Result<ValueId, RSignal> {
    if value == ValueId::NIL || vector_length(heap, value) == Some(0) {
        return Ok(value);
    }
    let value = match heap.object(value) {
        Some(RObject::String(_)) => value,
        _ if coerce => {
            let texts = strings_of_value(heap, interner, value).map_err(RSignal::from)?;
            heap.alloc(RObject::String(texts))
        }
        _ => {
            return Err(EvalError::Condition(
                "attempt to set invalid 'class' attribute".to_string(),
            )
            .into());
        }
    };
    let classes = string_vec(heap, interner, value);
    if classes.iter().any(|c| c == "factor") && types::type_name(heap, x) != "integer" {
        return Err(EvalError::Condition(
            "adding class \"factor\" to an invalid object".to_string(),
        )
        .into());
    }
    Ok(value)
}

/// R_set_class in GNU coerce.c treats a single basic class as a storage
/// request. Neither oldClass<- nor direct attribute replacement does this.
pub(super) fn basic_class_assignment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    class: ValueId,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(RObject::String(classes)) = heap.object(class) else {
        return Ok(None);
    };
    let Some(&first) = classes.first() else {
        return Ok(None);
    };
    let target = interner.string_text(first);
    if target == "matrix" {
        let rank = get_attrib(heap, interner, x, "dim")
            .and_then(|id| vector_length(heap, id))
            .unwrap_or(0);
        if rank != 2 {
            return Err(EvalError::Condition(format!("invalid to set the class to matrix unless the dimension attribute is of length 2 (was {rank})")).into());
        }
    }
    let matrix_and_array =
        classes.len() == 2 && target == "matrix" && interner.string_text(classes[1]) == "array";
    if classes.len() != 1 && !matrix_and_array {
        return Ok(None);
    }
    if target == "array"
        && get_attrib(heap, interner, x, "dim")
            .and_then(|id| vector_length(heap, id))
            .unwrap_or(0)
            == 0
    {
        return Err(EvalError::TypeError(
            "cannot set class to \"array\" unless the dimension attribute has length > 0",
        )
        .into());
    }
    let source = types::type_name(heap, x);
    let mode = match target {
        "matrix" | "array" => source,
        "numeric" if matches!(source, "integer" | "double") => source,
        "numeric" | "double" => "double",
        "integer" => "integer",
        "logical" => "logical",
        "complex" => "complex",
        "character" => "character",
        "raw" => "raw",
        _ => return Ok(None),
    };
    let roots = heap.eval.eval_roots.frame();
    let object = roots.protect(copy_with_attrib(heap, interner, x, "class", ValueId::NIL)?);
    if let Some(slot) = heap.get_mut(object)
        && slot.flags.s4()
    {
        slot.flags.set_s4(false);
        if interner.string_text(first) != "array" {
            let warning = if matrix_and_array {
                "Setting class(x) to multiple strings (\"matrix\", \"array\", ...); result will no longer be an S4 object".to_owned()
            } else {
                format!(
                    "Setting class(x) to \"{}\" sets attribute to NULL; result will no longer be an S4 object",
                    interner.string_text(first)
                )
            };
            signal_warning(heap, interner, &warning, caller_env)?;
        }
    }
    if mode == source {
        return Ok(Some(object));
    }
    let len = vector_length(heap, object).unwrap_or(0);
    if object != ValueId::NIL && vector_length(heap, object).is_none() {
        return Err(EvalError::Condition(format!(
            "cannot coerce type '{source}' to vector of type '{mode}'"
        ))
        .into());
    }
    heap.check_allocation(
        len,
        match mode {
            "complex" => 16,
            "double" | "character" => 8,
            _ => 4,
        },
    )?;
    let converted = match mode {
        "integer" => coerce_integer(heap, interner, object, caller_env)?,
        "double" => coercion::coerce_double(heap, interner, object, Some(caller_env))?,
        "complex" => coercion::coerce_complex(heap, interner, object, caller_env)?,
        "character" => coercion::coerce_character_storage(heap, interner, object)?,
        "logical" => {
            let logical = coerce_logical(heap, interner, object)?;
            if let Some(RObject::Logical(values)) = heap.object_mut(logical) {
                for value in values {
                    if *value != r_core::object::NA_INTEGER {
                        *value = i32::from(*value != 0);
                    }
                }
            }
            logical
        }
        "raw" => coercion::coerce_raw(heap, interner, object, caller_env)?,
        _ => unreachable!(),
    };
    if matches!(
        heap.object(object),
        Some(RObject::List(_) | RObject::Expression(_))
    ) {
        if let Some(names) = get_attrib(heap, interner, object, "names") {
            return Ok(Some(copy_with_attrib(
                heap, interner, converted, "names", names,
            )?));
        }
    } else {
        copy_shallow_attributes(heap, object, converted);
    }
    Ok(Some(converted))
}

/// `class(x)`: the class attribute when present, otherwise GNU's implicit
/// class — matrix/array for dimensioned vectors, the type name otherwise.
pub fn class_getter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    Ok(data_class(heap, interner, operands[0]))
}

pub(in crate::primitives) fn data_class(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> ValueId {
    if let Some(class) = get_attrib(heap, interner, value, "class") {
        return class;
    }
    let implicit = if let Some(dim) = get_attrib(heap, interner, value, "dim") {
        if vector_length(heap, dim) == Some(2) {
            return heap.alloc(RObject::String(vec![
                interner.intern_string("matrix"),
                interner.intern_string("array"),
            ]));
        }
        "array"
    } else {
        match heap.object(value) {
            Some(RObject::Real(_)) => "numeric",
            Some(RObject::Integer(_)) => "integer",
            Some(RObject::Logical(_)) => "logical",
            Some(RObject::String(_)) => "character",
            Some(RObject::List(_)) => "list",
            Some(RObject::Raw(_)) => "raw",
            Some(RObject::Complex(_)) => "complex",
            Some(RObject::Expression(_)) => "expression",
            Some(RObject::Symbol { .. }) => "name",
            Some(RObject::Environment { .. }) => "environment",
            Some(RObject::Closure { .. } | RObject::Primitive(_)) => "function",
            Some(RObject::Pairlist { .. } | RObject::S4Object) => types::type_name(heap, value),
            Some(RObject::Language { car, .. }) => match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => match interner.symbol_name(*name) {
                    "if" | "for" | "while" | "=" | "<-" | "(" | "{" => interner.symbol_name(*name),
                    _ => "call",
                },
                _ => "call",
            },
            Some(RObject::Bytecode(_)) => "bytecode",
            Some(RObject::External(_)) => "externalptr",
            None if value == ValueId::EMPTY_ENV => "environment",
            _ => "NULL",
        }
    };
    let implicit = implicit.to_owned();
    heap.alloc(RObject::String(vec![interner.intern_string(&implicit)]))
}

pub(in crate::primitives) fn dot_class2_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's class inspection: explicit class attribute wins,
    // unclassed atoms report their implicit class pair.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let classes = dispatch::dispatch_classes(heap, interner, operands[0])?;
    let interned: Vec<_> = classes.iter().map(|c| interner.intern_string(c)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}
