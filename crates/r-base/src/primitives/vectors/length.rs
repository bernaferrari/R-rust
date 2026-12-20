use super::*;

/// `length(x)` — element count as a length-one integer, GNU exactly for
/// atomic and list vectors.
pub fn length_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    // Empty ... expands to no argument cells. Additional arguments
    // still evaluate before the builtin checks arity, without materializing
    // a compact vector just to reject the call.
    if !matches!(pairlist_parts(heap, args), Some((_, ValueId::NIL, _))) {
        let mut cursor = args;
        let mut count = 0;
        let limit = heap.live_count();
        while let Some((expr, tail, _)) = pairlist_parts(heap, cursor) {
            if count == limit {
                return Err(EvalError::TypeError("cyclic argument list").into());
            }
            count += 1;
            if expr == ValueId::MISSING {
                return Err(EvalError::Condition(format!("argument {count} is empty")).into());
            }
            roots.protect(types::metadata_operand(heap, interner, cursor, caller_env)?);
            cursor = tail;
        }
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to 'length' which requires 1"
        ))
        .into());
    }
    let operands = [roots.protect(types::metadata_operand(heap, interner, args, caller_env)?)];
    // GNU's internal genericity exactly as do_length arranges: a classed
    // object dispatches `length.<class>` when the method resolves — the
    // POSIXlt method reading its time-point count through the method
    // rather than the underlying component list — unclassed objects and
    // methodless classes falling through to the primitive measurement.
    // The strict argument evaluates once before the probe exactly as GNU's
    // single evaluation arranges.
    let s4_args = match pairlist_parts(heap, args) {
        Some((_, cdr, tag)) => {
            // length is a GNU builtin: the object cell reaching do_length is
            // the already-evaluated value rather than the source expression.
            // Forwarding that value keeps side-effecting object expressions
            // single-evaluated and makes substitute(x) in an S4 method read
            // the value exactly as the internal generic's dispatch arranges.
            heap.alloc(RObject::Pairlist {
                car: operands[0],
                cdr,
                tag,
            })
        }
        None => args,
    };
    if let Some(result) =
        s4::dispatch_primitive(heap, interner, LENGTH, operands[0], s4_args, caller_env)?
    {
        return Ok(result);
    }
    if let Some(result) =
        try_method_dispatch_evaluated(heap, interner, "length", args, &operands, caller_env)?
    {
        return Ok(result);
    }
    let len = storage_length(heap, operands[0])?;
    if let Ok(n) = i32::try_from(len) {
        Ok(heap.alloc(RObject::Integer(vec![n])))
    } else {
        Ok(heap.alloc(RObject::Real(vec![len as f64])))
    }
}

fn pairlist_chain_len(heap: &Heap, start: ValueId, initial: usize) -> Result<usize, RSignal> {
    let mut count = initial;
    let mut cursor = start;
    let limit = heap.live_count();
    while cursor != ValueId::NIL {
        let Some(RObject::Pairlist { cdr: next, .. }) = heap.object(cursor) else {
            break;
        };
        if count >= limit {
            return Err(EvalError::TypeError("cyclic pairlist").into());
        }
        count += 1;
        cursor = *next;
    }
    Ok(count)
}

pub(in crate::primitives) fn storage_length(
    heap: &Heap,
    source: ValueId,
) -> Result<usize, RSignal> {
    if source == ValueId::NIL {
        return Ok(0);
    }
    if source == ValueId::EMPTY_ENV {
        return Ok(0);
    }
    let length = match heap.object(source) {
        Some(RObject::Altrep(provider)) => provider.len(),
        Some(RObject::Logical(v)) => v.len(),
        Some(RObject::Integer(v)) => v.len(),
        Some(RObject::Real(v)) => v.len(),
        Some(RObject::Complex(v)) => v.len(),
        Some(RObject::String(v)) => v.len(),
        Some(RObject::Raw(v)) => v.len(),
        Some(RObject::List(v)) => v.len(),
        Some(RObject::Expression(v)) => v.len(),
        // GNU measures a symbol, closure, primitive, S4, external ptr, weak ref,
        // bytecode, or promise as length 1; environments measure their frame
        // occupancy (the empty environment consequently reports zero).
        Some(RObject::Symbol { .. })
        | Some(RObject::Closure { .. })
        | Some(RObject::Primitive(_))
        | Some(RObject::S4Object)
        | Some(RObject::External(_))
        | Some(RObject::WeakRef { .. })
        | Some(RObject::Bytecode(_))
        | Some(RObject::Promise { .. }) => 1,
        Some(RObject::Environment { frame, .. }) => match frame {
            r_core::object::EnvFrame::Empty => 0,
            r_core::object::EnvFrame::Single(_) => 1,
            r_core::object::EnvFrame::List(bindings) => bindings.as_slice().len(),
            r_core::object::EnvFrame::Hash(map) => map.entries().count(),
        },

        Some(RObject::Nil) => 0,
        // GNU: length of a pairlist counts the chain nodes.
        Some(RObject::Pairlist { .. }) => pairlist_chain_len(heap, source, 0)?,
        // GNU: length of a call counts the operator plus every argument.
        Some(RObject::Language { cdr, .. }) => pairlist_chain_len(heap, *cdr, 1)?,
        // GNU's null extent exactly: the empty object measures zero; the
        // missing-argument symbol measures one like any other symbol.
        None if source == ValueId::NIL => 0usize,
        None if source == ValueId::MISSING => 1usize,
        _ => return Err(EvalError::TypeError("length requires a vector").into()),
    };
    Ok(length)
}

/// GNU array.c dispatch_xlength. Avoid evaluating language objects stored
/// as list elements. Only classed values can invoke a length method.
fn dispatched_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    env: ValueId,
) -> Result<usize, RSignal> {
    if get_attrib(heap, interner, x, "class").is_none() {
        return storage_length(heap, x);
    }
    let roots = heap.eval.eval_roots.frame();
    let forced = heap.alloc(RObject::Promise {
        expr: x,
        env,
        value: x,
    });
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let v = length_primitive(heap, interner, args, env)?;
    match heap.object(v) {
        Some(RObject::Integer(n)) if !n.is_empty() && n[0] >= 0 => Ok(n[0] as usize),
        Some(RObject::Real(n))
            if !n.is_empty() && n[0].is_finite() && n[0] >= 0.0 && n[0] <= (1u64 << 52) as f64 =>
        {
            Ok(n[0] as usize)
        }
        _ => Err(EvalError::TypeError("invalid length").into()),
    }
}

fn element_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    i: usize,
    env: ValueId,
) -> Result<usize, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let element = if get_attrib(heap, interner, x, "class").is_some() {
        // GNU passes a double subscript to user-defined [[ methods.
        let index = heap.alloc(RObject::Real(vec![(i + 1) as f64]));
        let args = roots.protect(evaluation::evaluated_pairlist(
            heap,
            interner,
            &[(x, String::new()), (index, String::new())],
        ));
        extract_primitive(heap, interner, args, env)?
    } else {
        match heap.object(x) {
            Some(RObject::List(v) | RObject::Expression(v)) => *v
                .get(i)
                .ok_or(EvalError::TypeError("subscript out of bounds"))?,
            _ => return Err(EvalError::TypeError("invalid list").into()),
        }
    };
    roots.protect(element);
    dispatched_length(heap, interner, element, env)
}

/// For a direct, side-effect-free base strsplit, lengths only needs field
/// boundaries. Count them without building the temporary list, strings or
/// interned fields. Never force a promise or touch an active binding here.
/// Unsupported argument matching, flags, encodings or methods use the
/// ordinary evaluator, including all warnings and replacement functions.
fn fixed_field_counts(
    heap: &mut Heap,
    interner: &SymbolInterner,
    args: ValueId,
    frame: ValueId,
) -> Option<EvalResult> {
    let symbol = |id| match heap.object(id)? {
        RObject::Symbol { name, .. } => Some(*name),
        _ => None,
    };
    let (input, rest, _) = pairlist_parts(heap, args)?;
    let (names, tail, _) = pairlist_parts(heap, rest)?;
    let binding = r_core::env::lookup_in_frame(heap, frame, symbol(input)?)?;
    let flag = r_core::env::lookup_in_frame(heap, frame, symbol(names)?)?;
    let &RObject::Promise {
        expr: default_names,
        value: ValueId::UNBOUND,
        ..
    } = heap.object(flag.value)?
    else {
        return None;
    };
    if tail != ValueId::NIL
        || binding.omitted
        || !flag.omitted
        || !matches!(heap.object(default_names), Some(RObject::Logical(v)) if v.as_slice() == [1])
        || flag.active
        || binding.active
        || heap.get(binding.value)?.flags.promise_interrupted()
    {
        return None;
    }
    let &RObject::Promise {
        expr,
        env,
        value: ValueId::UNBOUND,
    } = heap.object(binding.value)?
    else {
        return None;
    };
    let &RObject::Language { car, mut cdr, .. } = heap.object(expr)? else {
        return None;
    };
    let head = symbol(car)?;
    if interner.symbol_name(head) != "strsplit" {
        return None;
    }
    let (owner, function) = r_core::env::lookup(heap, env, head)?;
    if function.active
        || Some(owner) != heap.packages.base_env_id
        || !matches!(heap.object(function.value), Some(RObject::Closure { env, .. }) if Some(*env) == heap.packages.base_namespace_id)
    {
        return None;
    }
    let mut slots = [None; 3];
    for (slot, formal) in slots.iter_mut().zip(["x", "split", "fixed"]) {
        let (arg, rest, tag) = pairlist_parts(heap, cdr)?;
        if tag != ValueId::NIL && interner.symbol_name(symbol(tag)?) != formal {
            return None;
        }
        let arg = if let Some(sym) = symbol(arg) {
            let (_, binding) = r_core::env::lookup(heap, env, sym)?;
            if binding.active || binding.omitted {
                return None;
            }
            binding.value
        } else {
            arg
        };
        if heap.get(arg)?.attrib != ValueId::NIL || heap.get(arg)?.flags.s4() {
            return None;
        }
        *slot = Some(heap.object(arg)?);
        cdr = rest;
    }
    let [
        Some(RObject::String(subjects)),
        Some(RObject::String(delims)),
        Some(RObject::Logical(fixed)),
    ] = slots
    else {
        return None;
    };
    if cdr != ValueId::NIL
        || fixed.as_slice() != [1]
        || delims.is_empty()
        || !delims
            .iter()
            .all(|&id| interner.string_bytes(id).is_ascii())
    {
        return None;
    }
    count_ascii_fields(heap, interner, subjects, delims)
        .map(|result| result.map(|v| heap.alloc(RObject::Integer(v))))
}

fn count_ascii_fields(
    heap: &Heap,
    interner: &SymbolInterner,
    subjects: &[r_core::intern::InternedStr],
    delims: &[r_core::intern::InternedStr],
) -> Option<Result<Vec<i32>, RSignal>> {
    if let Err(error) = heap.check_allocation(subjects.len(), size_of::<i32>()) {
        return Some(Err(error.into()));
    }
    let mut lengths = Vec::with_capacity(subjects.len());
    for (i, &id) in subjects.iter().enumerate() {
        if i.is_multiple_of(256)
            && let Err(error) = heap.check_numerical_limits()
        {
            return Some(Err(error.into()));
        }
        let text = interner.string_bytes(id);
        if text.len() > 4096 || !text.is_ascii() {
            return None;
        }
        let sep = interner.string_bytes(delims[i % delims.len()]);
        let n = if text == b"\0NA" || sep == b"\0NA" {
            1
        } else if sep.is_empty() {
            text.len()
        } else if let [byte] = sep {
            text.iter().filter(|b| *b == byte).count()
                + usize::from(!text.is_empty() && !text.ends_with(sep))
        } else {
            interner
                .string_text(id)
                .split_terminator(interner.string_text(delims[i % delims.len()]))
                .count()
        };
        lengths.push(i32::try_from(n).ok()?);
    }
    Some(Ok(lengths))
}

pub fn lengths_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(counts) = fixed_field_counts(heap, interner, args, caller_env) {
        return counts;
    }
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let x = operands[0];
    let use_names = coerce_logical_scalar(heap, operands[1])?
        .ok_or(EvalError::TypeError("invalid 'use.names' value"))?;
    if let Some(value) =
        try_method_dispatch_evaluated(heap, interner, "lengths", args, &operands, caller_env)?
    {
        return Ok(value);
    }
    let list = match heap.object(x) {
        Some(RObject::List(_) | RObject::Expression(_) | RObject::S4Object) => true,
        Some(
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::String(_)
            | RObject::Raw(_)
            | RObject::Altrep(_)
            | RObject::Nil,
        ) => false,
        _ if x == ValueId::NIL => false,
        _ => return Err(EvalError::TypeError("'x' must be a list or atomic vector").into()),
    };
    let mut n = dispatched_length(heap, interner, x, caller_env)?;
    heap.check_allocation(n, size_of::<i32>())?;
    let mut short = Vec::new();
    let too_large = |_| EvalError::TypeError("allocation is too large");
    short.try_reserve_exact(n).map_err(too_large)?;
    if list {
        // No method can run while both the container and its elements
        // are plain. Resume normal dispatch at the first attributed item.
        if let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(x)
            && get_attrib(heap, interner, x, "class").is_none()
        {
            for &item in items {
                if !heap
                    .get(item)
                    .is_some_and(|s| s.attrib == ValueId::NIL && !s.flags.s4())
                {
                    break;
                }
                let Ok(len) = i32::try_from(storage_length(heap, item)?) else {
                    break;
                };
                short.push(len);
            }
        }
        for i in short.len()..n {
            let len = element_length(heap, interner, x, i, caller_env)?;
            let Ok(len) = i32::try_from(len) else { break };
            short.push(len);
        }
    } else {
        short.resize(n, 1);
    }
    let result = if short.len() == n {
        heap.alloc(RObject::Integer(short))
    } else {
        // GNU retries the entire traversal for long elements. Release the
        // narrow buffer before dispatching length and admitting its replacement.
        drop(short);
        n = dispatched_length(heap, interner, x, caller_env)?;
        heap.check_allocation(n, size_of::<f64>())?;
        let mut wide = Vec::new();
        wide.try_reserve_exact(n).map_err(too_large)?;
        for i in 0..n {
            wide.push(element_length(heap, interner, x, i, caller_env)? as f64);
        }
        heap.alloc(RObject::Real(wide))
    };
    let mut result = roots.protect(result);
    for key in ["dim", "names", "dimnames"] {
        if key != "dim" && !use_names {
            break;
        }
        if let Some(attr) = get_attrib(heap, interner, x, key) {
            if key == "names"
                && let Some(count) = vector_length(heap, attr)
                && count > n
            {
                return Err(EvalError::Condition(format!(
                    "'names' attribute [{count}] must be the same length as the vector [{n}]"
                ))
                .into());
            }
            result = roots.protect(copy_with_attrib(heap, interner, result, key, attr)?);
        }
    }
    Ok(result)
}
