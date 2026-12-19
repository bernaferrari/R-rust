use super::super::*;
use super::attributes::{
    arithmetic_warning, array_dim_attribute, dim_values, finalize_array_binary_result,
    propagate_attributes,
};
use super::numeric::fold_numeric;
use super::ops::eval_ops_operands;

/// Extract a logical view of a value with GNU coercion: numeric zero is
/// FALSE, nonzero TRUE, NA propagates as the integer NA sentinel.
pub fn logicals_of_value(heap: &Heap, value: ValueId) -> Result<Vec<i32>, EvalError> {
    match heap.object(value) {
        Some(RObject::Logical(values)) => Ok(values.clone()),
        Some(RObject::Integer(values)) => Ok(values.clone()),
        Some(RObject::Real(values)) => Ok(values
            .iter()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else if *v != 0.0 {
                    1
                } else {
                    0
                }
            })
            .collect()),
        // GNU's logic coercion accepts complex operands: either component
        // nonzero is TRUE, both zero FALSE, and a NaN/NA component poisons
        // the logical value exactly as numeric NA does.
        Some(RObject::Complex(values)) => Ok(values
            .iter()
            .map(|z| {
                if z.r.is_nan() || z.i.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    (z.r != 0.0 || z.i != 0.0) as i32
                }
            })
            .collect()),
        // GNU's zero-length arrangement exactly — the logical coercion
        // walks elements, so a zero-length input of any type yields
        // logical(0) before the elementwise type check ever fires (the
        // PR#14244 back-compatibility arrangement for !list()).
        Some(RObject::Nil) | None if value == ValueId::NIL => Ok(Vec::new()),
        Some(RObject::List(values)) if values.is_empty() => Ok(Vec::new()),
        Some(RObject::Expression(values)) if values.is_empty() => Ok(Vec::new()),
        Some(RObject::String(values)) if values.is_empty() => Ok(Vec::new()),
        Some(RObject::Raw(values)) if values.is_empty() => Ok(Vec::new()),
        _ => Err(EvalError::TypeError(
            "logical operand must be logical or numeric",
        )),
    }
}

/// `&` and `|` — elementwise logic with GNU NA semantics: NA & FALSE is
/// FALSE, NA & TRUE is NA, NA | TRUE is TRUE, NA | FALSE is NA. Length
/// recycling follows the arithmetic rule.
pub fn logic_elementwise(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU do_logic evaluates the builtin's argument spine, attempts Ops
    // dispatch, and only then applies binary arity checking. The ordering is
    // observable: a classed one-operand call reaches a method whose second
    // formal simply stays missing.
    let roots = heap.eval.eval_roots.frame();
    let operands = eval_ops_operands(heap, interner, args, caller_env, &roots)?;
    if let Some(value) =
        dispatch::group_method(heap, interner, "Ops", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands.len() != 2 {
        let generic = if op == AND { "&" } else { "|" };
        let count = operands.len();
        return Err(EvalError::Condition(format!(
            "{} argument{} passed to '{}' which requires 2",
            count,
            if count == 1 { "" } else { "s" },
            generic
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
    // GNU logic.c length-mismatch warning: whenever both operands are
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
    if matches!(heap.object(operands[0]), Some(RObject::Raw(_)))
        && matches!(heap.object(operands[1]), Some(RObject::Raw(_)))
    {
        let lefts = match heap.object(operands[0]) {
            Some(RObject::Raw(v)) => v.clone(),
            _ => Vec::new(),
        };
        let rights = match heap.object(operands[1]) {
            Some(RObject::Raw(v)) => v.clone(),
            _ => Vec::new(),
        };
        let len = if lefts.is_empty() || rights.is_empty() {
            0
        } else {
            lefts.len().max(rights.len())
        };
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let a = lefts[i % lefts.len()];
            let b = rights[i % rights.len()];
            out.push(if op == AND { a & b } else { a | b });
        }
        let result = heap.alloc(RObject::Raw(out));
        return finalize_array_binary_result(heap, interner, operands[0], operands[1], result);
    }
    let a = logicals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let b = logicals_of_value(heap, operands[1]).map_err(RSignal::from)?;
    let na = r_core::object::NA_INTEGER;
    let combine = |x: i32, y: i32| -> i32 {
        let xt = x != 0 && x != na;
        let yt = y != 0 && y != na;
        if op == AND {
            if (x != na && !xt) || (y != na && !yt) {
                0 // either operand definitely FALSE
            } else if x == na || y == na {
                na
            } else {
                (xt && yt) as i32
            }
        } else {
            if xt || yt {
                1 // either operand definitely TRUE
            } else if x == na || y == na {
                na
            } else {
                0
            }
        }
    };
    let folded = fold_numeric(a, b, op, combine).map_err(RSignal::from)?;
    let result = heap.alloc(RObject::Logical(folded));
    finalize_array_binary_result(heap, interner, operands[0], operands[1], result)
}

/// `!` — elementwise negation; NA stays NA, exactly GNU.
pub fn logic_not(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() != 1 {
        let count = raw.len();
        return Err(EvalError::Condition(format!(
            "{} argument{} passed to '!' which requires 1",
            count,
            if count == 1 { "" } else { "s" }
        ))
        .into());
    }
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?;
    // GNU routes unary `!` through the same Ops dispatch gate as the
    // binary operators before falling back to logical coercion.
    if let Some(value) =
        dispatch::group_method(heap, interner, "Ops", NOT, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    let input = operands[0];
    if let Some(RObject::Raw(bytes)) = heap.object(input) {
        heap.check_allocation(bytes.len(), 1)?;
        let inverted = bytes.iter().map(|&b| !b).collect();
        let result = heap.alloc(RObject::Raw(inverted));
        copy_shallow_attributes(heap, input, result);
        return Ok(result);
    }
    if input == ValueId::NIL {
        return Err(EvalError::TypeError("invalid argument type").into());
    }
    let keep_all_attrs = matches!(heap.object(input), Some(RObject::Logical(_)));
    let values = logicals_of_value(heap, input)
        .map_err(|_| EvalError::TypeError("invalid argument type"))?;
    let na = r_core::object::NA_INTEGER;
    let out: Vec<i32> = values
        .into_iter()
        .map(|v| if v == na { na } else { (v == 0) as i32 })
        .collect();
    let mut result = heap.alloc(RObject::Logical(out));
    // GNU's do_logic3 (`logic.c`): logical/raw inputs preserve all attributes
    // (including class/tsp); numeric inputs coerced to logical preserve only
    // dim, dimnames, and names.
    if keep_all_attrs {
        Ok(propagate_attributes(
            heap,
            interner,
            operands[0],
            operands[0],
            result,
        ))
    } else {
        for attr_name in ["dim", "dimnames", "names"] {
            if let Some(av) = get_attrib(heap, interner, operands[0], attr_name) {
                result = copy_with_attrib(heap, interner, result, attr_name, av)
                    .map_err(RSignal::from)?;
            }
        }
        Ok(result)
    }
}

/// GNU logic.c checks each operand only when forced. Check type
/// before length and reject long inputs without materializing ALTREP.
pub fn logic_short_circuit(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    let operator = if op == SHORT_AND { "&&" } else { "||" };
    if parts.len() != 2 {
        return Err(
            EvalError::Condition(format!("'{operator}' operator requires 2 arguments")).into(),
        );
    }
    let na = r_core::object::NA_INTEGER;
    let scalar = |heap: &Heap,
                  interner: &SymbolInterner,
                  value: ValueId,
                  side: char|
     -> Result<i32, EvalError> {
        let valid = match heap.object(value) {
            Some(RObject::Logical(_) | RObject::Real(_) | RObject::Complex(_)) => true,
            Some(RObject::Integer(_)) => !is_factor(heap, interner, value),
            Some(RObject::Altrep(provider)) => match provider.logical_type() {
                r_core::object::AltrepLogicalType::Unknown => false,
                r_core::object::AltrepLogicalType::Integer => !is_factor(heap, interner, value),
                _ => true,
            },
            _ => false,
        };
        if !valid {
            return Err(EvalError::Condition(format!(
                "invalid '{side}' type in 'x {operator} y'"
            )));
        }
        let len = heap
            .object(value)
            .and_then(r_core::altrep::vector_len)
            .unwrap_or(0);
        match len {
            0 => Ok(na),
            1 => Ok(coercion::scalar_as_logical(heap, interner, value)),
            n => Err(EvalError::Condition(format!(
                "'length = {n}' in coercion to 'logical(1)'"
            ))),
        }
    };
    let left = eval(heap, interner, parts[0], caller_env)?;
    let left = force_if_promise(heap, interner, left)?;
    let left_first = scalar(heap, interner, left, 'x')?;

    // Does the left operand decide the outcome without the right?
    let decided = if op == SHORT_AND {
        left_first == 0
    } else {
        left_first != 0 && left_first != na
    };
    if decided {
        let verdict = if op == SHORT_AND { 0 } else { 1 };
        return Ok(heap.alloc(RObject::Logical(vec![verdict])));
    }

    let right = eval(heap, interner, parts[1], caller_env)?;
    let right = force_if_promise(heap, interner, right)?;
    let right_first = scalar(heap, interner, right, 'y')?;

    let result = if op == SHORT_AND {
        if right_first == 0 {
            0
        } else if left_first == na || right_first == na {
            na
        } else {
            1
        }
    } else {
        if right_first != 0 && right_first != na {
            1
        } else if left_first == na || right_first == na {
            na
        } else {
            0
        }
    };
    Ok(heap.alloc(RObject::Logical(vec![result])))
}

pub(in crate::primitives) fn any_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Summary methods see all forced operands. The default coerces one
    // vector at a time and stops after the first decisive vector.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut operands = Vec::new();
    let mut flag = None;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", operands.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = roots.protect(force_if_promise(heap, interner, evaluated)?);
        if matches!(heap.object(tag), Some(RObject::Symbol{name,..}) if interner.symbol_name(*name)=="na.rm")
        {
            flag = Some(operands.len());
        }
        operands.push(value);
        cursor = cdr;
    }
    if let Some(value) =
        dispatch::group_method(heap, interner, "Summary", id, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    let na_rm = if let Some(i) = flag {
        let value = operands.remove(i);
        if let Some(n) = heap.object(value).and_then(r_core::altrep::vector_len)
            && n > 1
            && !matches!(
                heap.object(value),
                Some(RObject::List(_) | RObject::Expression(_))
            )
        {
            return Err(EvalError::Condition(format!(
                "'length = {n}' in coercion to 'logical(1)'"
            ))
            .into());
        }
        coercion::scalar_as_logical(heap, interner, value) != 0
    } else {
        false
    };
    let decisive = id == ANY;
    let mut missing = false;
    for input in operands {
        if vectors::storage_length(heap, input)? == 0 {
            continue;
        }
        if let Some(RObject::Altrep(provider)) = heap.object(input)
            && let Some(sequence) = provider.compact_integer_sequence()
            && let Some((lo, hi)) = sequence.bounds()
        {
            let value = if decisive {
                lo != 0 || hi != 0
            } else {
                lo > 0 || hi < 0
            };
            if value == decisive {
                return Ok(heap.alloc(RObject::Logical(vec![i32::from(value)])));
            }
            continue;
        }
        let kind = match heap.object(input) {
            Some(RObject::Primitive(id)) if id.is_special() => "special",
            _ => types::type_name(heap, input),
        };
        let direct = matches!(kind, "integer" | "logical");
        if !direct {
            conditions::signal_warning_with_call(
                heap,
                interner,
                &format!("coercing argument of type '{kind}' to logical"),
                caller_env,
                heap.eval.primitive_call,
            )?;
        }
        materialize_operand(heap, input)?;
        let converted = match kind {
            "logical" | "integer" => input,
            "environment" => {
                return Err(
                    EvalError::TypeError("environments cannot be coerced to other types").into(),
                );
            }
            "S4" => {
                return Err(EvalError::TypeError(
                    "no method for coercing this S4 class to a vector",
                )
                .into());
            }
            "symbol" => {
                return Err(EvalError::TypeError(
                    "'symbol' object cannot be coerced to type 'logical'",
                )
                .into());
            }
            "special" | "builtin" | "externalptr" | "closure" | "weakref" => {
                return Err(EvalError::Condition(format!(
                    "cannot coerce type '{kind}' to vector of type 'logical'"
                ))
                .into());
            }
            _ => {
                if let Some(n) = vector_length(heap, input) {
                    heap.check_allocation(n, size_of::<i32>())?;
                }
                coercion::coerce_logical(heap, interner, input)?
            }
        };
        let Some(RObject::Logical(values) | RObject::Integer(values)) = heap.object(converted)
        else {
            return Err(EvalError::TypeError("invalid logical vector").into());
        };
        for (index, &x) in values.iter().enumerate() {
            if index.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            if x == r_core::object::NA_INTEGER {
                missing = true;
            } else if (x != 0) == decisive {
                return Ok(heap.alloc(RObject::Logical(vec![i32::from(decisive)])));
            }
        }
    }
    let answer = if missing && !na_rm {
        r_core::object::NA_INTEGER
    } else {
        i32::from(!decisive)
    };
    Ok(heap.alloc(RObject::Logical(vec![answer])))
}

#[cfg(test)]
mod boolean_altrep {
    use super::*;
    use r_core::object::{AltrepLogicalType, AltrepProvider};
    use std::{cell::Cell, rc::Rc};

    #[derive(Debug)]
    struct Logical {
        reads: Rc<Cell<usize>>,
        n: usize,
    }

    impl AltrepProvider for Logical {
        fn len(&self) -> usize {
            self.n
        }
        fn logical_type(&self) -> AltrepLogicalType {
            AltrepLogicalType::Logical
        }
        fn elt_int(&self, index: usize) -> Option<i32> {
            self.reads.set(self.reads.get() + 1);
            (index < self.n).then_some(1)
        }
    }

    #[test]
    fn boolean_altrep_materializes_only_visited_arguments_after_admission() {
        for (len, short_circuit, deny, expected) in [
            (4, false, false, 4),
            (0, false, false, 0),
            (4, true, false, 0),
            (100_000, false, true, 0),
        ] {
            let mut heap = Heap::new();
            let mut interner = SymbolInterner::new();
            let reads = Rc::new(Cell::new(0));
            let value = heap.alloc(RObject::Altrep(Rc::new(Logical {
                reads: reads.clone(),
                n: len,
            })));
            let mut args = heap.alloc(RObject::Pairlist {
                car: value,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            if short_circuit {
                let yes = heap.alloc(RObject::Logical(vec![1]));
                args = heap.alloc(RObject::Pairlist {
                    car: yes,
                    cdr: args,
                    tag: ValueId::NIL,
                });
            }
            if deny {
                heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 4096);
            }
            let result = any_builtin(&mut heap, &mut interner, ANY, args, ValueId::EMPTY_ENV);
            assert_eq!(result.is_err(), deny);
            assert_eq!(reads.get(), expected);
            if let Ok(id) = result {
                assert!(
                    matches!(heap.object(id),Some(RObject::Logical(v)) if v==&[i32::from(short_circuit || len>0)])
                );
            }
        }
    }
}
