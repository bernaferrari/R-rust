use super::*;
use r_core::support::extended::{Extended, USE_EXTENDED};
use r_math::special::mlutils::R_pow_di as pow_di;
use std::borrow::Cow;

pub(super) mod complex_ops;
mod subtotal;

/// Evaluate every actual operand of an Ops call before entering the
/// primitive body. GNU builtins evaluate the whole actual-argument spine;
/// do_arith/do_relop then attempt group dispatch before checking binary
/// arity. That ordering is observable because a one-argument dispatched
/// method can simply leave its second formal missing.
fn eval_ops_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    roots: &r_core::roots::RootFrame,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    for _ in 0..100_000 {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", operands.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        roots.protect(forced);
        operands.push(roots.protect(materialize_operand(heap, forced)?));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(operands)
}

/// Ops.difftime compares durations in seconds. Its mixed-unit sums and
/// differences use the same conversion. Keep names and dimensions for
/// the subsequent binary operation and propagate integer NA as NA_real_.
fn difftime_seconds(heap: &mut Heap, interner: &SymbolInterner, value: ValueId) -> EvalResult {
    let scale = unit_seconds(&difftime_units(heap, interner, value));
    if scale == 1.0 {
        return Ok(value);
    }
    let mut values = numeric_input(heap, value)?.into_reals().into_owned();
    for x in &mut values {
        *x *= scale;
    }
    let scaled = heap.alloc(RObject::Real(values));
    copy_shallow_attributes(heap, value, scaled);
    Ok(scaled)
}

pub fn arithmetic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Unary forms: `+x` is the identity, `-x` negates — GNU folds both into
    // the same primitive as the binary operators. Arity is decided by the
    // call's actual operand count, not by successful prefix extraction.
    if matches!(op, ADD | SUB)
        && let Some(RObject::Pairlist { cdr, .. }) = heap.object(args)
        && !matches!(heap.object(*cdr), Some(RObject::Pairlist { .. }))
        && let Ok(unary) = eval_args(heap, interner, args, caller_env, 1)
    {
        if let Some(value) =
            dispatch::group_method(heap, interner, "Ops", op, args, caller_env, &unary)?
        {
            return Ok(value);
        }
        // GNU's unary Ops.factor routing exactly — the single-operand
        // lattice dispatching exactly as the binary arrangement arranges.
        if is_factor(heap, interner, unary[0]) || is_ordered_classed(heap, interner, unary[0]) {
            let ordered_involved = is_ordered_classed(heap, interner, unary[0]);
            let method = if ordered_involved {
                "Ops.ordered"
            } else {
                "Ops.factor"
            };
            let raw = raw_args(heap, args);
            if let Some(routed) =
                eval_ops_method_call(heap, interner, method, op, &raw, 1, caller_env)
            {
                return routed;
            }
        }
        if let Some(RObject::Complex(vals)) = heap.object(unary[0]) {
            let folded: Vec<r_core::object::RComplex> = vals
                .iter()
                .map(|z| {
                    if op == ADD {
                        *z
                    } else {
                        r_core::object::RComplex { r: -z.r, i: -z.i }
                    }
                })
                .collect();
            return Ok(heap.alloc(RObject::Complex(folded)));
        }
        // GNU's unary error lattice exactly — non-numeric operands
        // raise the unary message exactly as the unary arrangement
        // arranges, NULL included.
        let unary_valid = matches!(
            heap.object(unary[0]),
            Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
        );
        if !unary_valid {
            return Err(RSignal::Error(EvalError::TypeError(
                "invalid argument to unary operator",
            )));
        }
        let was_logical = matches!(heap.object(unary[0]), Some(RObject::Logical(_)));
        let operand = numeric_input(heap, unary[0]).map_err(RSignal::from)?;
        return match operand {
            NumericInput::Integer(values) => {
                let folded = values
                    .iter()
                    .copied()
                    .map(|v| {
                        if v == r_core::object::NA_INTEGER || op == ADD {
                            v
                        } else {
                            v.wrapping_neg()
                        }
                    })
                    .collect();
                let mut bare = heap.alloc(RObject::Integer(folded));
                if was_logical {
                    // GNU's R_unary (`arithmetic.c`): logical coerced to integer
                    // keeps only dim, dimnames, and names (dropping class/tsp).
                    for attr_name in ["dim", "dimnames", "names"] {
                        if let Some(av) = get_attrib(heap, interner, unary[0], attr_name) {
                            bare = copy_with_attrib(heap, interner, bare, attr_name, av)
                                .map_err(RSignal::from)?;
                        }
                    }
                    Ok(bare)
                } else {
                    Ok(propagate_attributes(
                        heap, interner, unary[0], unary[0], bare,
                    ))
                }
            }
            NumericInput::Real(values) => {
                let folded = values
                    .iter()
                    .copied()
                    .map(|v| if op == ADD { v } else { -v })
                    .collect();
                let bare = heap.alloc(RObject::Real(folded));
                Ok(propagate_attributes(
                    heap, interner, unary[0], unary[0], bare,
                ))
            }
        };
    }
    let roots = heap.eval.eval_roots.frame();
    let operands = eval_ops_operands(heap, interner, args, caller_env, &roots)?;
    let left_classed = operands
        .first()
        .is_some_and(|&v| get_attrib(heap, interner, v, "class").is_some());
    let right_classed = operands
        .get(1)
        .is_some_and(|&v| get_attrib(heap, interner, v, "class").is_some());
    if (left_classed || right_classed)
        && let Some(value) =
            dispatch::group_method(heap, interner, "Ops", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands.len() != 2 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    // GNU's Ops.POSIXt conversion exactly — POSIXlt operands read their
    // instants through the ct conversion exactly as the method arranges,
    // the arithmetic proceeding over POSIXct-classed numerics.
    let mut operands = operands;
    for (operand, classed) in operands.iter_mut().zip([left_classed, right_classed]) {
        let original = *operand;
        if classed
            && is_posixlt_classed(heap, interner, original)
            && let Some(epochs) = posixlt_to_epochs(heap, interner, original)?
        {
            // Names ride the conversion exactly as the attribute
            // lattice arranges — the year component's names carrying
            // onto the instant vector.
            let mut ct = heap.alloc(RObject::Real(epochs));
            let class = heap.alloc(RObject::String(vec![
                interner.intern_string("POSIXct"),
                interner.intern_string("POSIXt"),
            ]));
            ct = copy_with_attrib(heap, interner, ct, "class", class).map_err(RSignal::from)?;
            // GNU's as.POSIXct.POSIXlt exactly — the governing zone rides
            // the instant as its scalar tzone, the first spelling of the
            // object's triple exactly as the conversion method arranges.
            // Arithmetic then propagates it onto the result exactly as
            // .check_tzones answers for a single zoned operand.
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
                if let Some(si) = comp_names.iter().position(|n| n == "year")
                    && let Some(elem_names) = get_attrib(heap, interner, fields[si], "names")
                {
                    ct = copy_with_attrib(heap, interner, ct, "names", elem_names)
                        .map_err(RSignal::from)?;
                }
            }
            *operand = ct;
        }
    }
    // GNU's Ops.factor routing exactly — arithmetic on a factor dispatches
    // to the group method exactly as the class lattice arranges, the call
    // carrying the raw expressions exactly as the attribution arranges.
    {
        let left_factor = left_classed
            && (is_factor(heap, interner, operands[0])
                || is_ordered_classed(heap, interner, operands[0]));
        let right_factor = right_classed
            && (is_factor(heap, interner, operands[1])
                || is_ordered_classed(heap, interner, operands[1]));
        if left_factor || right_factor {
            let ordered_involved = is_ordered_classed(heap, interner, operands[0])
                || (operands.len() > 1 && is_ordered_classed(heap, interner, operands[1]));
            let method = if ordered_involved {
                "Ops.ordered"
            } else {
                "Ops.factor"
            };
            let raw = raw_args(heap, args);
            if let Some(routed) = eval_ops_method_call(
                heap,
                interner,
                method,
                op,
                &raw,
                operands.len().max(1),
                caller_env,
            ) {
                return routed;
            }
        }
    }
    let left_date = left_classed && is_date_classed(heap, interner, operands[0]);
    let right_date = right_classed && is_date_classed(heap, interner, operands[1]);
    let left_posix = left_classed && is_posixct_classed(heap, interner, operands[0]);
    let right_posix = right_classed && is_posixct_classed(heap, interner, operands[1]);
    let left_dt = left_classed && is_difftime_classed(heap, interner, operands[0]);
    let right_dt = right_classed && is_difftime_classed(heap, interner, operands[1]);
    let duration = (left_dt || right_dt) && !(left_date || right_date || left_posix || right_posix);
    let duration_units = if duration {
        match op {
            DIV if right_dt => {
                return Err(EvalError::Condition(
                    "second argument of / cannot be a \"difftime\" object".into(),
                )
                .into());
            }
            MUL if left_dt && right_dt => {
                return Err(EvalError::Condition(
                    "both arguments of * cannot be \"difftime\" objects".into(),
                )
                .into());
            }
            ADD | SUB | MUL | DIV => {}
            _ => {
                return Err(EvalError::Condition(format!(
                    "'{}' not defined for \"difftime\" objects",
                    dispatch::ops_generic_name(op)
                ))
                .into());
            }
        }
        let first = if left_dt { operands[0] } else { operands[1] };
        let units = difftime_units(heap, interner, first);
        if left_dt && right_dt && units != difftime_units(heap, interner, operands[1]) {
            for value in &mut operands {
                *value = difftime_seconds(heap, interner, *value)?;
                roots.protect(*value);
            }
            Some("secs".to_owned())
        } else {
            Some(units)
        }
    } else {
        None
    };
    // .difftime() sets class and units on the arithmetic result, including
    // when a longer numeric vector supplied its attributes or it is empty.
    let finish = |heap: &mut Heap, interner: &mut SymbolInterner, result: ValueId| {
        if let Some(units) = duration_units {
            let class = heap.alloc(RObject::String(vec![interner.intern_string("difftime")]));
            let units = heap.alloc(RObject::String(vec![interner.intern_string(&units)]));
            install_attribute_in_place(heap, interner, result, "class", class);
            install_attribute_in_place(heap, interner, result, "units", units);
        }
        result
    };
    // Date methods round durations to whole days (ties to even) before
    // adding or subtracting them. POSIXt retains fractional seconds.
    if (left_dt || right_dt) && !duration && matches!(op, ADD | SUB) {
        let value = if left_dt {
            &mut operands[0]
        } else {
            &mut operands[1]
        };
        let seconds = unit_seconds(&difftime_units(heap, interner, *value));
        let mut values = numeric_input(heap, *value)?.into_reals().into_owned();
        for x in &mut values {
            if left_posix || right_posix {
                *x *= seconds;
            } else {
                let days = if seconds < 86400.0 {
                    *x / (86400.0 / seconds)
                } else {
                    *x * (seconds / 86400.0)
                };
                *x = days.round_ties_even();
            }
        }
        *value = heap.alloc(RObject::Real(values));
        roots.protect(*value);
    }
    // GNU's R_binary pre-pass exactly: once both operands are known to be
    // arithmetic types, length-one arrays shed their dimension against a
    // vector operand, conformability and time-series lengths are checked,
    // and the recycling warning fires before the fold. The shape metadata
    // the attribute lattice reads below is the adjusted operand pair.
    let arithmetic_types_valid = operands.iter().all(|operand| {
        matches!(
            heap.object(*operand),
            Some(RObject::Nil)
                | Some(RObject::Logical(_))
                | Some(RObject::Integer(_))
                | Some(RObject::Real(_))
                | Some(RObject::Complex(_))
        ) || *operand == ValueId::NIL
    });
    let operands = if arithmetic_types_valid {
        prepare_binary_operands(heap, interner, operands, caller_env)?
    } else {
        operands
    };
    // Complex arithmetic: either operand complex promotes both exactly as
    // GNU's type lattice, complex being the highest arithmetic type.
    let complex_involved = matches!(heap.object(operands[0]), Some(RObject::Complex(_)))
        || matches!(heap.object(operands[1]), Some(RObject::Complex(_)));
    if complex_involved {
        let result = complex_arithmetic(heap, interner, op, operands[0], operands[1])?;
        return Ok(finish(heap, interner, result));
    }
    let left = numeric_input(heap, operands[0]).map_err(RSignal::from)?;
    let right = numeric_input(heap, operands[1]).map_err(RSignal::from)?;
    match (left, right) {
        (NumericInput::Integer(a), NumericInput::Integer(b)) if op != DIV && op != POW => {
            if op == IDIV {
                let folded = fold_recycled(a, b, |x, y| {
                    // GNU R floors integer quotients. The missing-value
                    // sentinel is excluded before the division.
                    if y == 0 || x == r_core::object::NA_INTEGER || y == r_core::object::NA_INTEGER
                    {
                        r_core::object::NA_INTEGER
                    } else {
                        (f64::from(x) / f64::from(y)).floor() as i32
                    }
                });
                let result = heap.alloc(RObject::Integer(folded));
                return Ok(propagate_arithmetic_attributes(
                    heap,
                    interner,
                    operands[0],
                    operands[1],
                    result,
                ));
            }
            use r_core::object::NA_INTEGER;

            let mut overflowed = false;
            let folded = fold_recycled(a, b, |x, y| {
                if x == NA_INTEGER || y == NA_INTEGER {
                    return NA_INTEGER;
                }
                if op == MOD {
                    if y == 0 {
                        return NA_INTEGER;
                    }
                    let remainder = x % y;
                    // GNU R uses the divisor's sign for nonzero remainders.
                    return if remainder != 0 && remainder.is_negative() != y.is_negative() {
                        remainder + y
                    } else {
                        remainder
                    };
                }
                let value = match op {
                    ADD => x.checked_add(y),
                    SUB => x.checked_sub(y),
                    _ => x.checked_mul(y),
                };
                // INT_MIN is reserved for NA, including when the machine
                // operation reaches it without reporting overflow.
                if let Some(value) = value
                    && value != NA_INTEGER
                {
                    value
                } else {
                    overflowed = true;
                    NA_INTEGER
                }
            });
            let result = heap.alloc(RObject::Integer(folded));
            if overflowed {
                let frame = heap.eval.eval_roots.frame();
                frame.protect(operands[0]);
                frame.protect(operands[1]);
                frame.protect(result);
                let call = heap.eval.primitive_call;
                crate::primitives::conditions::signal_warning_with_call(
                    heap,
                    interner,
                    "NAs produced by integer overflow",
                    caller_env,
                    call,
                )?;
            }
            let result =
                propagate_arithmetic_attributes(heap, interner, operands[0], operands[1], result);
            Ok(finish(heap, interner, result))
        }
        (a, b) => {
            let left_reals = a.into_reals();
            let right_reals = b.into_reals();
            let mut warnings = 0;
            let folded = fold_real_arithmetic(op, &left_reals, &right_reals, &mut warnings);
            let result = heap.alloc(RObject::Real(folded));
            if warnings != 0 {
                // One warning per affected quotient. Handlers can run gc(),
                // mutate bindings or abort while the result awaits attributes.
                let frame = heap.eval.eval_roots.frame();
                frame.protect(operands[0]);
                frame.protect(operands[1]);
                frame.protect(result);
                for _ in 0..warnings {
                    heap.check_numerical_limits()?;
                    super::conditions::signal_warning(
                        heap,
                        interner,
                        "probable complete loss of accuracy in modulus",
                        caller_env,
                    )?;
                }
            }
            // GNU's datetime arithmetic discipline: the classed operand's
            // attribute chain wins regardless of position, and each class
            // pair follows its exact method matrix.
            let left_date = left_classed && is_date_classed(heap, interner, operands[0]);
            let right_date = right_classed && is_date_classed(heap, interner, operands[1]);
            let result = if (left_date && !right_date) || (left_posix && !right_posix) {
                propagate_attributes(heap, interner, operands[0], operands[0], result)
            } else if (right_date && !left_date) || (right_posix && !left_posix) {
                propagate_attributes(heap, interner, operands[1], operands[1], result)
            } else {
                propagate_arithmetic_attributes(heap, interner, operands[0], operands[1], result)
            };
            let op_text = match op {
                ADD => "+",
                SUB => "-",
                MUL => "*",
                DIV => "/",
                POW => "^",
                MOD => "%%",
                _ => "op",
            };
            // POSIXct mirrors the Date matrix exactly, in seconds, with
            // POSIXt in the message text precisely as GNU's method.
            if left_posix && right_posix && op != SUB {
                return Err(EvalError::Condition(format!(
                    "binary '{op_text}' is not defined for \"POSIXt\" objects"
                ))
                .into());
            }
            if left_posix && !right_posix && op != SUB && op != ADD {
                return Err(EvalError::Condition(format!(
                    "'{op_text}' not defined for \"POSIXt\" objects"
                ))
                .into());
            }
            if right_posix && !left_posix && op == SUB {
                return Err(EvalError::Condition(
                    "can only subtract from \"POSIXt\" objects".to_string(),
                )
                .into());
            }
            if left_posix && op == SUB && !right_posix {
                let right_classed = get_attrib(heap, interner, operands[1], "class").is_some();
                if right_classed && !right_dt {
                    return Err(EvalError::Condition(
                        "can only subtract numbers from \"POSIXt\" objects".to_string(),
                    )
                    .into());
                }
            }
            if left_posix && right_posix && op == SUB {
                // The difference is in seconds — GNU auto-selects the
                // unit tier off the smallest absolute finite difference
                // exactly as the difftime method arranges. Names ride
                // the stamped result exactly as the attribute lattice.
                let secs = numeric_vector(heap, result);
                let (unit_name, divisor) = auto_difftime_units(&secs);
                let scaled: Vec<f64> = secs
                    .iter()
                    .map(|&s| if s.is_nan() { s } else { s / divisor })
                    .collect();
                let bare = heap.alloc(RObject::Real(scaled));
                let class = heap.alloc(RObject::String(vec![interner.intern_string("difftime")]));
                let units = heap.alloc(RObject::String(vec![interner.intern_string(unit_name)]));
                let mut with_class = copy_with_attrib(heap, interner, bare, "class", class)
                    .map_err(RSignal::from)?;
                with_class = copy_with_attrib(heap, interner, with_class, "units", units)
                    .map_err(RSignal::from)?;
                if let Some(elem_names) = get_attrib(heap, interner, result, "names") {
                    with_class = copy_with_attrib(heap, interner, with_class, "names", elem_names)
                        .map_err(RSignal::from)?;
                }
                return Ok(with_class);
            }
            // GNU's exact Date arithmetic error matrix: non-subtraction
            // between Dates, multiplication of a Date by anything, and
            // subtraction of a Date from a number all raise distinct
            // conditions exactly as the oracle pins.
            if left_date && right_date && op != SUB {
                return Err(EvalError::Condition(format!(
                    "binary {op_text} is not defined for \"Date\" objects"
                ))
                .into());
            }
            if left_date && op != SUB && op != ADD {
                return Err(EvalError::Condition(format!(
                    "{op_text} not defined for \"Date\" objects"
                ))
                .into());
            }
            if right_date && !left_date && op == SUB {
                return Err(EvalError::Condition(
                    "can only subtract from \"Date\" objects".to_string(),
                )
                .into());
            }
            // Subtracting a classed non-number from a Date is the exact
            // "can only subtract numbers" condition — foo-classed input
            // is not a number for arithmetic purposes in GNU.
            if left_date && op == SUB && !right_date {
                let right_classed = get_attrib(heap, interner, operands[1], "class").is_some();
                let right_difftime = is_difftime_classed(heap, interner, operands[1]);
                if right_classed && !right_difftime {
                    return Err(EvalError::Condition(
                        "can only subtract numbers from \"Date\" objects".to_string(),
                    )
                    .into());
                }
            }
            if left_date && right_date && op == SUB {
                // Strip the Date class, stamp difftime with units=days.
                let stripped =
                    remove_attrib(heap, interner, result, "class").map_err(RSignal::from)?;
                let class = heap.alloc(RObject::String(vec![interner.intern_string("difftime")]));
                let units = heap.alloc(RObject::String(vec![interner.intern_string("days")]));
                let with_class = copy_with_attrib(heap, interner, stripped, "class", class)
                    .map_err(RSignal::from)?;
                return copy_with_attrib(heap, interner, with_class, "units", units)
                    .map_err(RSignal::from);
            }
            Ok(finish(heap, interner, result))
        }
    }
}

/// Read one object's attribute chain in chain order as `(name, value)`
/// entries. GNU's attribute store is a tagged pairlist; order is observable
/// through `attributes()` and through copyMostAttrib's replacement lattice.
fn attribute_entries(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<(String, ValueId)> {
    let mut entries = Vec::new();
    let mut cursor = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        entries.push((name, car));
        cursor = cdr;
    }
    entries
}

/// Rebuild an attribute chain from ordered entries. The chain nodes are
/// freshly allocated, while the values retain their identities exactly as
/// GNU's shallow attribute installation arranges.
pub(super) fn build_attribute_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(String, ValueId)],
) -> ValueId {
    let mut chain = ValueId::NIL;
    for (name, value) in entries.iter().rev() {
        let sym = interner.intern_symbol(name);
        let tag = heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::UNBOUND,
            internal: ValueId::UNBOUND,
        });
        chain = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: chain,
            tag,
        });
    }
    chain
}

fn remove_attribute_in_place(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    attr_name: &str,
) {
    let entries: Vec<(String, ValueId)> = attribute_entries(heap, interner, target)
        .into_iter()
        .filter(|(name, _)| name != attr_name)
        .collect();
    let chain = build_attribute_chain(heap, interner, &entries);
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = chain;
    }
}

/// GNU `installAttrib` on a fresh result: replacement keeps the existing
/// chain position while a new attribute appends at the chain end. This
/// ordering is visible when two operands carry overlapping custom
/// attributes — the right operand is copied first and the left then
/// overwrites in place.
pub(super) fn install_attribute_in_place(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    attr_name: &str,
    attr_value: ValueId,
) {
    if attr_value == ValueId::NIL {
        remove_attribute_in_place(heap, interner, target, attr_name);
        return;
    }
    let mut cursor = heap
        .get(target)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut last = ValueId::NIL;
    let mut found = false;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { cdr, tag, .. }) => (*cdr, *tag),
            _ => break,
        };
        let matches_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == attr_name,
            _ => false,
        };
        if matches_name {
            if let Some(RObject::Pairlist { car, .. }) = heap.object_mut(cursor) {
                *car = attr_value;
            }
            found = true;
            break;
        }
        last = cursor;
        cursor = cdr;
    }
    if found {
        return;
    }
    let sym = interner.intern_symbol(attr_name);
    let tag = heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    let node = heap.alloc(RObject::Pairlist {
        car: attr_value,
        cdr: ValueId::NIL,
        tag,
    });
    if last != ValueId::NIL {
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(last) {
            *cdr = node;
        }
    } else if let Some(slot) = heap.get_mut(target) {
        slot.attrib = node;
    }
}

/// GNU `copyMostAttrib`: every attribute except names, dim and dimnames
/// copies in source-chain order. The object-level S4 bit follows the input
/// exactly as the C implementation's explicit bit copy arranges.
pub(super) fn copy_most_attribs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    target: ValueId,
) {
    for (name, value) in attribute_entries(heap, interner, source) {
        if name != "names" && name != "dim" && name != "dimnames" {
            install_attribute_in_place(heap, interner, target, &name, value);
        }
    }
    let source_s4 = heap.get(source).is_some_and(|slot| slot.flags.s4);
    if let Some(slot) = heap.get_mut(target) {
        slot.flags.s4 = source_s4;
    }
}

/// Whether GNU's `isArray` sees this operand: a nonempty integer dim
/// attribute on a vector. Arithmetic operands reaching this lattice are
/// already numeric vectors or NULL.
fn array_dim_attribute(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<ValueId> {
    let dim = get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim) {
        Some(RObject::Integer(values)) if !values.is_empty() => Some(dim),
        _ => None,
    }
}

fn dim_values(heap: &Heap, dim: ValueId) -> Vec<i32> {
    match heap.object(dim) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => Vec::new(),
    }
}

fn strip_array_dimension(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<ValueId, RSignal> {
    // GNU removes dim through removeAttrib, whose dim case strips dimnames
    // at the same time. Names and every non-shape attribute survive.
    let without_dim = remove_attrib(heap, interner, value, "dim").map_err(RSignal::from)?;
    remove_attrib(heap, interner, without_dim, "dimnames").map_err(RSignal::from)
}

fn arithmetic_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    operands: &[ValueId],
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let frame = heap.eval.eval_roots.frame();
    for operand in operands {
        frame.protect(*operand);
    }
    let call = heap.eval.primitive_call;
    crate::primitives::conditions::signal_warning_with_call(heap, interner, text, caller_env, call)
}

/// GNU R_binary's shape prelude. Length-one arrays in array/vector
/// arithmetic shed their dimensions after the deprecation warning;
/// two arrays must have identical extents; recycling warnings precede the
/// elementwise fold exactly as arithmetic.c arranges.
fn prepare_binary_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut operands: Vec<ValueId>,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    if operands.len() != 2 {
        return Ok(operands);
    }
    let mut left = operands[0];
    let mut right = operands[1];
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let mut left_array = array_dim_attribute(heap, interner, left).is_some();
    let mut right_array = array_dim_attribute(heap, interner, right).is_some();
    if left_array != right_array {
        if left_array && left_len == 1 && right_len != 1 {
            if right_len != 0 {
                arithmetic_warning(
                    heap,
                    interner,
                    &[left, right],
                    "Recycling array of length 1 in array-vector arithmetic is deprecated.\n  Use c() or as.vector() instead.",
                    caller_env,
                )?;
            }
            left = strip_array_dimension(heap, interner, left)?;
        }
        if right_array && right_len == 1 && left_len != 1 {
            if left_len != 0 {
                arithmetic_warning(
                    heap,
                    interner,
                    &[left, right],
                    "Recycling array of length 1 in vector-array arithmetic is deprecated.\n  Use c() or as.vector() instead.",
                    caller_env,
                )?;
            }
            right = strip_array_dimension(heap, interner, right)?;
        }
    }
    operands[0] = left;
    operands[1] = right;
    left_array = array_dim_attribute(heap, interner, left).is_some();
    right_array = array_dim_attribute(heap, interner, right).is_some();
    if left_array && right_array {
        let left_dims = dim_values(heap, array_dim_attribute(heap, interner, left).unwrap());
        let right_dims = dim_values(heap, array_dim_attribute(heap, interner, right).unwrap());
        if left_dims != right_dims {
            return Err(EvalError::Condition("non-conformable arrays".to_string()).into());
        }
    }
    // Time-series operands carry tsp independently of class. The ts side
    // must be at least as long as the vector side exactly as GNU's
    // ERROR_TSVEC_MISMATCH lattice arranges.
    let left_ts = get_attrib(heap, interner, left, "tsp").is_some();
    let right_ts = get_attrib(heap, interner, right, "tsp").is_some();
    if left_ts && !right_ts && left_len < right_len || right_ts && !left_ts && right_len < left_len
    {
        return Err(EvalError::Condition("time-series/vector length mismatch".to_string()).into());
    }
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
            &[left, right],
            "longer object length is not a multiple of shorter object length",
            caller_env,
        )?;
    }
    Ok(operands)
}

/// GNU attribute discipline for elementwise arithmetic: copyMostAttrib
/// copies class and user attributes from every operand whose length is the
/// result length (right first, left overwriting conflicts), while names,
/// dim and dimnames are excluded there and rebuilt by R_binary's shape
/// lattice. Names tie in the left operand's favor only when their length
/// spans the result; array dimnames prefer the left non-NULL margin.
pub fn propagate_arithmetic_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> ValueId {
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let result_len = vector_length(heap, result).unwrap_or(0);
    if result_len != 0 {
        let right_attrib = heap
            .get(right)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL)
            != ValueId::NIL;
        let left_attrib = heap
            .get(left)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL)
            != ValueId::NIL;
        if result_len == right_len && right_attrib {
            copy_most_attribs(heap, interner, right, result);
        }
        if result_len == left_len && left_attrib {
            copy_most_attribs(heap, interner, left, result);
        }
    }

    let left_dim = array_dim_attribute(heap, interner, left);
    let right_dim = array_dim_attribute(heap, interner, right);
    let left_array = left_dim.is_some();
    let right_array = right_dim.is_some();
    let dims = if left_array && (right_array || right_len != 0 || left_len == 0) {
        left_dim
    } else if right_array && (left_len != 0 || right_len == 0) {
        right_dim
    } else {
        None
    };
    if let Some(dim) = dims {
        install_attribute_in_place(heap, interner, result, "dim", dim);
        let xnames = get_attrib(heap, interner, left, "dimnames");
        let ynames = get_attrib(heap, interner, right, "dimnames");
        if let Some(dimnames) = xnames.or(ynames) {
            install_attribute_in_place(heap, interner, result, "dimnames", dimnames);
        }
    } else {
        let arrays_involved = left_array || right_array;
        let xnames = if arrays_involved {
            get_attrib(heap, interner, left, "dimnames")
        } else {
            get_attrib(heap, interner, left, "names")
        };
        let ynames = if arrays_involved {
            get_attrib(heap, interner, right, "dimnames")
        } else {
            get_attrib(heap, interner, right, "names")
        };
        // arithmetic.c tests `XLENGTH(val) == xlength(xnames)` before
        // considering the right operand. A missing left names attribute is
        // length zero, so a zero-length result takes the first branch even
        // when the right operand carries empty names.
        let xnames_len = xnames
            .map(|names| vector_length(heap, names).unwrap_or(0))
            .unwrap_or(0);
        let ynames_len = ynames
            .map(|names| vector_length(heap, names).unwrap_or(0))
            .unwrap_or(0);
        if xnames_len == result_len {
            if let Some(names) = xnames {
                install_attribute_in_place(heap, interner, result, "names", names);
            }
        } else if ynames_len == result_len
            && let Some(names) = ynames
        {
            install_attribute_in_place(heap, interner, result, "names", names);
        }
    }

    let left_ts = get_attrib(heap, interner, left, "tsp").is_some();
    let right_ts = get_attrib(heap, interner, right, "tsp").is_some();
    if left_ts || right_ts {
        let source = if left_ts { left } else { right };
        if let Some(tsp) = get_attrib(heap, interner, source, "tsp") {
            install_attribute_in_place(heap, interner, result, "tsp", tsp);
        }
        let class = get_attrib(heap, interner, source, "class").unwrap_or(ValueId::NIL);
        install_attribute_in_place(heap, interner, result, "class", class);
    }
    result
}

/// GNU attribute discipline for elementwise arithmetic: the result carries
/// the attribute chain of the longer operand (ties favor the left), so
/// names survive vector arithmetic and dim/dimnames survive matrix
/// arithmetic exactly.
/// GNU's binary array/logic/relop conformability check and attribute
/// propagation (matching `r-source/src/main/relop.c` and `logic.c`):
/// - Two dimensioned operands with differing `dim` error with "non-conformable arrays".
/// - When `result_len == 0`: a 0-extent array operand retains its `dim` and
///   `dimnames`, whereas a non-empty array combined with a 0-length vector or
///   NULL yields a bare 0-length vector.
/// - When `result_len > 0`: any dimensioned operand whose `prod(dim) != result_len`
///   errors with "dims [product ...] do not match the length of object [...]".
fn finalize_array_binary_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> EvalResult {
    let dim_vec = |heap: &Heap, v: ValueId| -> Option<Vec<i32>> {
        let d = get_attrib(heap, interner, v, "dim")?;
        match heap.object(d) {
            Some(RObject::Integer(vals)) => Some(vals.clone()),
            Some(RObject::Real(vals)) => Some(vals.iter().map(|&x| x as i32).collect()),
            _ => None,
        }
    };
    let left_dim = dim_vec(heap, left);
    let right_dim = dim_vec(heap, right);
    if let (Some(ld), Some(rd)) = (&left_dim, &right_dim)
        && ld != rd
    {
        return Err(EvalError::Condition("non-conformable arrays".to_string()).into());
    }
    let result_len = vector_length(heap, result).unwrap_or(0);
    // A zero-length vector drops the dimensions of a non-empty array.
    // Zero-extent arrays still carry their shape and dimension labels.
    if let Some(dim) = left_dim.as_ref().or(right_dim.as_ref()) {
        if result_len == 0 && !dim.contains(&0) {
            return Ok(result);
        }
        let prod: usize = dim.iter().map(|&x| x.max(0) as usize).product();
        if prod != result_len {
            return Err(EvalError::Condition(format!(
                "dims [product {prod}] do not match the length of object [{result_len}]"
            ))
            .into());
        }
        let mut out = result;
        for name in ["dim", "dimnames"] {
            if let Some(value) = get_attrib(heap, interner, left, name)
                .or_else(|| get_attrib(heap, interner, right, name))
            {
                out = copy_with_attrib(heap, interner, out, name, value).map_err(RSignal::from)?;
            }
        }
        return Ok(out);
    }

    // GNU logic.c and relop.c use the first names vector that fits the
    // result, including explicit character(0) on an empty operand.
    let mut out = result;
    for operand in [left, right] {
        if let Some(names) = get_attrib(heap, interner, operand, "names")
            && vector_length(heap, names) == Some(result_len)
        {
            out = copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)?;
            break;
        }
    }
    Ok(out)
}

pub fn propagate_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> ValueId {
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let source = if left_len >= right_len { left } else { right };
    let chain = heap
        .get(source)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    // GNU's copyNames discipline exactly — element names truncate to the
    // result length exactly as the attribute copying arranges, oversized
    // chains never inflating the result.
    let result_len = vector_length(heap, result).unwrap_or(0);
    if let Some(names) = get_attrib(heap, interner, result, "names")
        && let Some(RObject::String(vals)) = heap.object(names)
        && vals.len() > result_len
    {
        let truncated: Vec<_> = vals.iter().take(result_len).copied().collect();
        let t = heap.alloc(RObject::String(truncated));
        if let Ok(v) = copy_with_attrib(heap, interner, result, "names", t) {
            return v;
        }
    }
    result
}

pub enum Numeric {
    Integer(Vec<i32>),
    Real(Vec<f64>),
}

pub use r_core::support::number_parse::parse_double_str as parse_gnu_double;

enum NumericInput<'a> {
    Integer(&'a [i32]),
    Real(&'a [f64]),
}

impl<'a> NumericInput<'a> {
    fn into_reals(self) -> Cow<'a, [f64]> {
        match self {
            NumericInput::Real(values) => Cow::Borrowed(values),
            NumericInput::Integer(values) => Cow::Owned(integer_reals(values)),
        }
    }
}

fn numeric_input(heap: &Heap, value: ValueId) -> Result<NumericInput<'_>, EvalError> {
    match heap.object(value) {
        // NULL participates as an empty numeric vector.
        Some(RObject::Nil) | None if value == ValueId::NIL => Ok(NumericInput::Integer(&[])),
        Some(RObject::Integer(values) | RObject::Logical(values)) => {
            Ok(NumericInput::Integer(values))
        }
        Some(RObject::Real(values)) => Ok(NumericInput::Real(values)),
        _ => Err(EvalError::TypeError(
            "non-numeric argument to binary operator",
        )),
    }
}

pub fn numeric_operands(heap: &Heap, value: ValueId) -> Result<Numeric, EvalError> {
    Ok(match numeric_input(heap, value)? {
        NumericInput::Integer(values) => Numeric::Integer(values.to_vec()),
        NumericInput::Real(values) => Numeric::Real(values.to_vec()),
    })
}

fn integer_reals(values: &[i32]) -> Vec<f64> {
    values
        .iter()
        .map(|&value| {
            if value == r_core::object::NA_INTEGER {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                f64::from(value)
            }
        })
        .collect()
}

pub fn as_reals(numeric: Numeric) -> Vec<f64> {
    match numeric {
        Numeric::Real(values) => values,
        Numeric::Integer(values) => integer_reals(&values),
    }
}

pub fn fold_numeric<T: Copy>(
    a: Vec<T>,
    b: Vec<T>,
    _op: PrimitiveId,
    f: impl Fn(T, T) -> T,
) -> Result<Vec<T>, EvalError> {
    Ok(fold_recycled(&a, &b, f))
}

/// GNU arithmetic.c's R_pow lattice exactly: the finite host pow path is
/// used only after zero/unit and small integer special cases, while all
/// infinite base/exponent combinations resolve through R's explicit IEEE
/// table rather than the host libm's negative-infinity shortcuts.
fn r_pow_gnu(x: f64, y: f64) -> f64 {
    if y == 2.0 {
        return x * x;
    }
    if x == 1.0 || y == 0.0 {
        return 1.0;
    }
    if x == 0.0 {
        if y > 0.0 {
            return 0.0;
        }
        if y < 0.0 {
            return f64::INFINITY;
        }
        return y;
    }
    if (-11.0..=11.0).contains(&x) {
        if y == 4.0 {
            return x * x * x * x;
        }
        if y == 3.0 {
            return x * x * x;
        }
    }
    if x.is_finite() && y.is_finite() {
        // Wasm pow loses a bit for some binary fractional exponents.
        // exp2 handles this base directly without taking a logarithm.
        if cfg!(target_arch = "wasm32") && x == 2.0 {
            return y.exp2();
        }
        return x.powf(y);
    }
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if !x.is_finite() {
        if x > 0.0 {
            return if y < 0.0 { 0.0 } else { f64::INFINITY };
        }
        if y.is_finite() && y == y.floor() {
            return if y < 0.0 {
                0.0
            } else if y % 2.0 != 0.0 {
                x
            } else {
                -x
            };
        }
    }
    if !y.is_finite() && x >= 0.0 {
        if y > 0.0 {
            return if x >= 1.0 { f64::INFINITY } else { 0.0 };
        }
        return if x < 1.0 { f64::INFINITY } else { 0.0 };
    }
    f64::NAN
}

// The pinned GNU oracle prioritizes signaling NaNs, then quiet NaNs in
// operand order. Select payloads as integers so Wasm engines cannot replace
// an R missing value with an unrelated canonical NaN. This rule applies to
// arithmetic operations only, never to a copied NA or an integer result.
fn arithmetic_nan(inputs: &[f64]) -> f64 {
    const QUIET: u64 = 1 << 51;
    if USE_EXTENDED {
        // SSE2 arithmetic quiets the first NaN in operand order. Invalid
        // divisions on this target return the negative indefinite NaN.
        return inputs
            .iter()
            .find(|v| v.is_nan())
            .map_or(-f64::NAN, |v| f64::from_bits(v.to_bits() | QUIET));
    }
    let mut first = None;
    for &v in inputs {
        if v.is_nan() {
            let bits = v.to_bits();
            if bits & QUIET == 0 {
                return f64::from_bits(bits | QUIET);
            }
            first.get_or_insert(v);
        }
    }
    first.unwrap_or(f64::NAN)
}

fn real_operation(x: f64, y: f64, result: f64) -> f64 {
    if result.is_nan() && (!USE_EXTENDED || x.is_nan() || y.is_nan()) {
        arithmetic_nan(&[x, y])
    } else {
        result
    }
}

// GNU arithmetic.c myfmod and myfloor, using the runtime's double-width
// long double. The pinned compiler fuses x - floor(q) * y. In particular,
// reusing x % y would miss both the rounded-quotient correction and the
// sign of a NaN from the negated quotient.
fn subtract_product(x: f64, q: f64, y: f64) -> f64 {
    let factor = -q.floor();
    let result = factor.mul_add(y, x);
    if result.is_nan() {
        arithmetic_nan(&[x, factor, y])
    } else {
        result
    }
}

fn opposite_signs(x: f64, y: f64) -> bool {
    (x < 0. && y > 0.) || (x > 0. && y < 0.)
}

const DIVISION_EPSILON: f64 = if USE_EXTENDED {
    1. / ((1u64 << 63) as f64)
} else {
    f64::EPSILON
};

fn real_modulus(x: f64, y: f64, warnings: &mut usize) -> f64 {
    if y == 0. {
        return f64::NAN;
    }
    if y.abs() * DIVISION_EPSILON > 1. && x.is_finite() && x.abs() <= y.abs() {
        return if x.abs() == y.abs() {
            0.
        } else if opposite_signs(x, y) {
            x + y
        } else {
            x
        };
    }
    let quotient = real_operation(x, y, x / y);
    if quotient.is_finite() && quotient.abs() * DIVISION_EPSILON > 1. {
        *warnings += 1;
    }
    if USE_EXTENDED {
        if quotient.is_finite() {
            return Extended::corrected_division(x, y, quotient, true);
        }
        // Conversion to x87 quiets signaling inputs. Its binary operations
        // prefer the larger NaN significand; invalid infinity subtraction
        // without an input NaN produces the x87 indefinite value.
        return [x, y]
            .into_iter()
            .filter(|v| v.is_nan())
            .map(|v| f64::from_bits(v.to_bits() | (1 << 51)))
            .max_by_key(|v| v.abs().to_bits())
            .unwrap_or(-f64::NAN);
    }
    let remainder = subtract_product(x, quotient, y);
    subtract_product(remainder, real_operation(remainder, y, remainder / y), y)
}

fn real_floor_division(x: f64, y: f64) -> f64 {
    let q = real_operation(x, y, x / y);
    if y == 0. || q.abs() * DIVISION_EPSILON > 1. || !q.is_finite() {
        return q;
    }
    if q.abs() < 1. {
        return if q < 0. || opposite_signs(x, y) {
            -1.
        } else {
            0.
        };
    }
    if USE_EXTENDED {
        return Extended::corrected_division(x, y, q, false);
    }
    let remainder = subtract_product(x, q, y);
    q.floor() + (remainder / y).floor()
}

fn fold_real_arithmetic(op: PrimitiveId, a: &[f64], b: &[f64], warnings: &mut usize) -> Vec<f64> {
    match op {
        ADD => fold_recycled(a, b, |x, y| real_operation(x, y, x + y)),
        SUB => fold_recycled(a, b, |x, y| real_operation(x, y, x - y)),
        MUL => fold_recycled(a, b, |x, y| real_operation(x, y, x * y)),
        POW => fold_recycled(a, b, |x, y| {
            // R_pow returns y itself when x is zero and y is NaN.
            if x == 0. && y.is_nan() {
                y
            } else {
                real_operation(x, y, r_pow_gnu(x, y))
            }
        }),
        IDIV => fold_recycled(a, b, real_floor_division),
        MOD => fold_recycled(a, b, |x, y| real_modulus(x, y, warnings)),
        _ => fold_recycled(a, b, |x, y| real_operation(x, y, x / y)),
    }
}

/// Recycle an operand only where its length demands it. Equal-length and
/// scalar-vector operations can walk straight through the contiguous slices.
fn fold_recycled<T: Copy>(a: &[T], b: &[T], mut f: impl FnMut(T, T) -> T) -> Vec<T> {
    match (a, b) {
        ([], _) | (_, []) => Vec::new(),
        ([x], ys) => ys.iter().map(|&y| f(*x, y)).collect(),
        (xs, [y]) => xs.iter().map(|&x| f(x, *y)).collect(),
        (xs, ys) if xs.len() == ys.len() => xs.iter().zip(ys).map(|(&x, &y)| f(x, y)).collect(),
        (xs, ys) => (0..xs.len().max(ys.len()))
            .map(|i| f(xs[i % xs.len()], ys[i % ys.len()]))
            .collect(),
    }
}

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
    if let (Some(RObject::Raw(lefts)), Some(RObject::Raw(rights))) =
        (heap.object(operands[0]), heap.object(operands[1]))
    {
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
        return Ok(heap.alloc(RObject::Logical(out)));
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
    if let Some(side) = df_side {
        let frame = operands[side];
        let other = operands[1 - side];
        let frame_on_left = side == 0;
        let (nrow, ncol) = data_frame_shape(heap, interner, frame).unwrap_or((0, 0));
        let columns: Vec<ValueId> = match heap.object(frame) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let rhs_len = vector_length(heap, other).unwrap_or(0);
        if rhs_len == ncol || rhs_len == 1 {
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
            return copy_with_attrib(heap, interner, logical, "dim", dim).map_err(RSignal::from);
        }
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
            let right_levels: Vec<String> = match get_attrib(heap, interner, operands[1], "levels")
            {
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
        return Ok(heap.alloc(RObject::Logical(out)));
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
        return Ok(heap.alloc(RObject::Logical(out)));
    }
    // GNU character comparison: when either operand is character the other
    // coerces, equality is exact and ordering lexicographic, and NA or NaN
    // participation poisons the element to NA logical exactly as numerics.
    let either_string = matches!(heap.object(operands[0]), Some(RObject::String(_)))
        || matches!(heap.object(operands[1]), Some(RObject::String(_)));
    if either_string {
        // GNU's coercion lattice exactly — logical, integer and real
        // operands coercing to character exactly as the type arrangement
        // arranges, NA propagating as NA exactly as coerce.c arranges.
        let coerce_strings =
            |heap: &Heap, interner: &mut SymbolInterner, v: ValueId| -> Vec<String> {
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
        let canonicalize = |heap: &Heap,
                            interner: &SymbolInterner,
                            v: ValueId,
                            coerced: Vec<String>|
         -> Vec<String> {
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
        return finalize_array_binary_result(heap, interner, original[0], original[1], result);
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

/// `sum`/`prod`/`min`/`max` — scalar folds with GNU NA propagation: any NA
/// element poisons the reduction (the slice has no na.rm yet). Integer and
/// logical inputs fold in integer arithmetic exactly as GNU does; real
/// inputs fold in real.
pub fn reduction(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Evaluate each argument once. Keep argument boundaries for sum,
    // which accumulates each vector separately before combining totals.
    let roots = heap.eval.eval_roots.frame();
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args = Vec::new();
    let mut na_rm = false;
    let mut seen_na_rm = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", inputs.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        roots.protect(value);
        evaluated_args.push(value);
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("na.rm") {
            if seen_na_rm {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(
                    heap,
                    interner,
                    if call == ValueId::NIL {
                        ValueId::NO_CALL
                    } else {
                        call
                    },
                );
                return Err(EvalError::TypeError(
                    "formal argument \"na.rm\" matched by multiple actual arguments",
                )
                .into());
            }
            seen_na_rm = true;
            na_rm = matches!(
                heap.object(value),
                Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
            );
        } else if value != ValueId::NIL {
            // GNU documents NULL as integer(0) in the variadic summary
            // lattice: it contributes no elements and, unlike a real or
            // character zero-length vector, no type promotion either.
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if let Some(value) = dispatch::group_method(
        heap,
        interner,
        "Summary",
        op,
        args,
        caller_env,
        &evaluated_args,
    )? {
        return Ok(value);
    }
    // GNU's temporal Summary methods: Date and POSIXt admit only the
    // extreme/range lattice, while difftime additionally admits sum. The
    // group-method table is still sparse in this port, so the fallback keeps
    // the same user-visible contract here rather than silently degrading the
    // result to a bare number.
    let first_input = inputs.first().copied();
    if let Some(source) = first_input {
        let temporal_date = is_date_classed(heap, interner, source);
        let temporal_posix = is_posixct_classed(heap, interner, source);
        if (temporal_date || temporal_posix) && matches!(op, SUM | PROD) {
            let generic = if op == SUM { "sum" } else { "prod" };
            let message = if temporal_date {
                format!("{generic} not defined for \"Date\" objects")
            } else {
                format!("'{generic}' not defined for \"POSIXt\" objects")
            };
            return Err(EvalError::Condition(message).into());
        }
        if is_difftime_classed(heap, interner, source) && op == PROD {
            return Err(EvalError::Condition(
                "'prod' not defined for \"difftime\" objects".to_string(),
            )
            .into());
        }
    }

    // GNU do_summary: only NULL/logical/integer/double/complex enter the
    // arithmetic reductions; min/max additionally admit character. Every
    // other SEXPTYPE is "invalid 'type' (<type>) of argument".
    for &input in &inputs {
        if let Some(RObject::Altrep(provider)) = heap.object(input)
            && let Some(sequence) = provider.compact_integer_sequence()
        {
            if op == SUM {
                continue;
            }
            if inputs.len() == 1
                && matches!(op, MIN | MAX)
                && get_attrib(heap, interner, input, "class").is_none()
                && let Some((lo, hi)) = sequence.bounds()
            {
                return Ok(heap.alloc(RObject::Integer(vec![if op == MIN { lo } else { hi }])));
            }
        }
        materialize_operand(heap, input)?;
        let object = heap.object(input);
        let admitted = match object {
            Some(RObject::Nil | RObject::Logical(_) | RObject::Integer(_) | RObject::Real(_)) => {
                true
            }
            Some(RObject::Complex(_)) => !matches!(op, MIN | MAX),
            Some(RObject::String(_)) => matches!(op, MIN | MAX),
            _ => false,
        };
        if !admitted {
            return Err(EvalError::Condition(format!(
                "invalid 'type' ({}) of argument",
                super::subset::extraction_type_name(object)
            ))
            .into());
        }
    }
    let difftime_sum = op == SUM
        && first_input.is_some_and(|source| is_difftime_classed(heap, interner, source))
        && inputs
            .iter()
            .all(|input| is_difftime_classed(heap, interner, *input));
    let mut reduction_inputs = inputs.clone();
    let mut difftime_target_units = first_input
        .map(|source| difftime_units(heap, interner, source))
        .unwrap_or_else(|| "secs".to_string());
    if difftime_sum {
        let input_units: Vec<String> = inputs
            .iter()
            .map(|input| difftime_units(heap, interner, *input))
            .collect();
        let mixed = input_units.iter().any(|units| units != &input_units[0]);
        if mixed {
            difftime_target_units = "secs".to_string();
        }
        let target_scale = unit_seconds(&difftime_target_units);
        if mixed {
            let mut scaled_inputs = Vec::with_capacity(inputs.len());
            for (input, units) in inputs.iter().zip(input_units.iter()) {
                let scale = unit_seconds(units) / target_scale;
                let values: Vec<f64> = reals_of_value(heap, *input)
                    .map_err(RSignal::from)?
                    .into_iter()
                    .map(|value| value * scale)
                    .collect();
                scaled_inputs.push(heap.alloc(RObject::Real(values)));
            }
            reduction_inputs = scaled_inputs;
        }
    }

    let folded = if op == SUM {
        let total = sum_arguments(heap, &reduction_inputs, na_rm)?;
        heap.alloc(total)
    } else {
        let combined = if reduction_inputs.is_empty() {
            // GNU seeds prod in REALSXP for absent or NULL inputs.
            // min/max use their
            // real infinities after the no-non-missing warning.
            if op == PROD {
                heap.alloc(RObject::Real(Vec::new()))
            } else {
                heap.alloc(RObject::Logical(Vec::new()))
            }
        } else if matches!(op, MIN | MAX)
            && reduction_inputs
                .iter()
                .any(|v| matches!(heap.object(*v), Some(RObject::String(_))))
        {
            // GNU summary.c (PR#17160): when any argument to min/max is character,
            // all arguments coerce to character (with logical -> integer "0"/"1"
            // before string conversion, matching GNU's summary coercion order).
            let na_int = r_core::object::NA_INTEGER;
            let na_str = interner.intern_string("\0NA");
            let mut out = Vec::new();
            for &inp in &reduction_inputs {
                match heap.object(inp).cloned() {
                    Some(RObject::String(vals)) => out.extend(vals),
                    Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                        for v in vals {
                            if v == na_int {
                                out.push(na_str);
                            } else {
                                out.push(interner.intern_string(&v.to_string()));
                            }
                        }
                    }
                    Some(RObject::Real(vals)) => {
                        for v in vals {
                            if v.is_nan() {
                                out.push(na_str);
                            } else {
                                out.push(interner.intern_string(&r_core::print::format_real(v)));
                            }
                        }
                    }
                    _ => {
                        let coerced = coercion::coerce_character(heap, interner, inp)?;
                        if let Some(RObject::String(vals)) = heap.object(coerced).cloned() {
                            out.extend(vals);
                        }
                    }
                }
            }
            heap.alloc(RObject::String(out))
        } else {
            concat_vectors(heap, &reduction_inputs)?
        };
        reduction_fold(
            heap,
            interner,
            op,
            combined,
            na_rm,
            caller_env,
            ReductionCall::Primitive,
        )?
    };
    if let Some(source) = first_input {
        if matches!(op, MIN | MAX)
            && (is_date_classed(heap, interner, source)
                || is_posixct_classed(heap, interner, source)
                || is_difftime_classed(heap, interner, source))
        {
            return preserve_range_attributes(heap, interner, folded, source);
        }
        if difftime_sum {
            let stamped = preserve_range_attributes(heap, interner, folded, source)?;
            if difftime_target_units != difftime_units(heap, interner, source) {
                let units = heap.alloc(RObject::String(vec![
                    interner.intern_string(&difftime_target_units),
                ]));
                return copy_with_attrib(heap, interner, stamped, "units", units)
                    .map_err(RSignal::from);
            }
            return Ok(stamped);
        }
    }
    Ok(folded)
}

/// Concatenate vectors exactly as `c()` — same-type fast path, numeric
/// promotion otherwise. Shared by the variadic reduction reshape.
pub fn concat_vectors(heap: &mut Heap, inputs: &[ValueId]) -> Result<ValueId, EvalError> {
    if inputs.len() == 1 {
        return Ok(inputs[0]);
    }
    let all_int = inputs.iter().all(|v| {
        matches!(
            heap.object(*v),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        )
    });
    if all_int {
        let mut out = Vec::new();
        for input in inputs {
            match heap.object(*input) {
                Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                    out.extend(values.iter().copied());
                }
                _ => {}
            }
        }
        return Ok(heap.alloc(RObject::Integer(out)));
    }
    if inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::Complex(_))))
    {
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut out = Vec::new();
        for input in inputs {
            match heap.object(*input) {
                Some(RObject::Complex(values)) => out.extend(values.iter().copied()),
                Some(RObject::Real(values)) => {
                    for &v in values {
                        if v.is_nan() && v.to_bits() as u32 == r_core::object::NA_REAL_BITS as u32 {
                            out.push(r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            });
                        } else {
                            out.push(r_core::object::RComplex { r: v, i: 0.0 });
                        }
                    }
                }
                Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                    for &v in values {
                        if v == r_core::object::NA_INTEGER {
                            out.push(r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            });
                        } else {
                            out.push(r_core::object::RComplex {
                                r: v as f64,
                                i: 0.0,
                            });
                        }
                    }
                }
                _ => {
                    for v in reals_of_value(heap, *input)? {
                        out.push(r_core::object::RComplex { r: v, i: 0.0 });
                    }
                }
            }
        }
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    let mut out = Vec::new();
    for input in inputs {
        out.extend(reals_of_value(heap, *input)?);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

fn sum_integer(values: &[i32], na_rm: bool) -> Option<f64> {
    use r_core::object::NA_INTEGER;

    if !na_rm && values.contains(&NA_INTEGER) {
        return None;
    }
    // Any u32-sized vector of i32s has a sum that fits in i64.
    let len = values.len();
    fn total(iter: impl Iterator<Item = i32>, len: usize) -> i128 {
        if len <= u32::MAX as usize {
            i128::from(iter.map(i64::from).sum::<i64>())
        } else {
            iter.map(i128::from).sum()
        }
    }
    let iter = values.iter().copied();
    Some(if na_rm {
        total(iter.filter(|&value| value != NA_INTEGER), len)
    } else {
        total(iter, len)
    } as f64)
}

/// As in GNU summary.c, choose a result type before visiting elements, then
/// add one subtotal per argument. Flattening changes rounding and needlessly
/// materializes compact sequences.
fn sum_arguments(heap: &Heap, inputs: &[ValueId], na_rm: bool) -> Result<RObject, EvalError> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};

    let complex = inputs
        .iter()
        .any(|&v| matches!(heap.object(v), Some(RObject::Complex(_))));
    let mut integer = !complex
        && !inputs
            .iter()
            .any(|&v| matches!(heap.object(v), Some(RObject::Real(_))));
    let mut total = RComplex { r: 0.0, i: 0.0 };
    for &input in inputs {
        let part = match heap.object(input) {
            Some(RObject::Altrep(provider)) => provider
                .compact_integer_sequence()
                .ok_or(EvalError::TypeError("invalid sum argument"))?
                .sum(),
            Some(RObject::Integer(values) | RObject::Logical(values)) => {
                let Some(part) = heap
                    .sequence_sum(input)
                    .or_else(|| sum_integer(values, na_rm))
                else {
                    let missing = f64::from_bits(NA_REAL_BITS);
                    return Ok(if complex {
                        RObject::Complex(vec![RComplex {
                            r: missing,
                            i: missing,
                        }])
                    } else if integer {
                        RObject::Integer(vec![NA_INTEGER])
                    } else {
                        RObject::Real(vec![missing])
                    });
                };
                part
            }
            Some(RObject::Real(values)) => heap
                .sequence_sum(input)
                .unwrap_or_else(|| subtotal::sum_real(values, na_rm)),
            Some(RObject::Complex(values)) => {
                let subtotal = subtotal::sum_complex(values, na_rm);
                if !total.i.is_nan() {
                    total.i += subtotal.i;
                }
                subtotal.r
            }
            _ => return Err(EvalError::TypeError("invalid sum argument")),
        };
        // Keep the first NaN payload across argument boundaries. Once an
        // integer total overflows, cancellation cannot demote it back.
        if !total.r.is_nan() {
            total.r += part;
        }
        integer &= total.r.abs() <= f64::from(i32::MAX);
    }
    Ok(if complex {
        RObject::Complex(vec![total])
    } else if integer {
        RObject::Integer(vec![total.r as i32])
    } else {
        RObject::Real(vec![total.r])
    })
}

/// The range fast path performs the same two reductions as base::.rangeNum.
/// Materialize their R calls only when a condition makes them observable.
#[derive(Clone, Copy)]
enum ReductionCall {
    Primitive,
    NumericRange,
    OtherRange,
}

impl ReductionCall {
    fn warning_call(self, heap: &mut Heap, names: &mut SymbolInterner, op: PrimitiveId) -> ValueId {
        if matches!(self, Self::Primitive) {
            return heap.eval.primitive_call;
        }
        let symbol =
            |heap: &mut Heap, name| heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        let head = symbol(
            heap,
            names.intern_symbol(if op == MIN { "min" } else { "max" }),
        );
        let x = symbol(heap, names.intern_symbol("x"));
        // Numeric inputs have already been filtered. Logical, character
        // and NULL inputs pass na.rm to both min and max explicitly.
        let tail = if matches!(self, Self::OtherRange) {
            let na_rm = symbol(heap, names.intern_symbol("na.rm"));
            heap.alloc(RObject::Pairlist {
                car: na_rm,
                cdr: ValueId::NIL,
                tag: na_rm,
            })
        } else {
            ValueId::NIL
        };
        let args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: tail,
            tag: ValueId::NIL,
        });
        heap.alloc(RObject::Language {
            car: head,
            cdr: args,
            tag: ValueId::NIL,
        })
    }
}

fn reduction_fold(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    input: ValueId,
    na_rm: bool,
    caller_env: ValueId,
    origin: ReductionCall,
) -> EvalResult {
    // GNU's character extreme lattice exactly as summary.c arranges — the
    // variadic combine already coerced every argument through the character
    // discipline, so the fold here compares lexicographically; NA positions
    // poison unless na.rm strips them, and an empty result answers NA with
    // the no-non-missing warning rather than the real infinity.
    if matches!(op, MIN | MAX)
        && let Some(RObject::String(vals)) = heap.object(input)
    {
        let vals = vals.clone();
        let na_str = interner.intern_string("\0NA");
        let mut seen: Option<r_core::intern::InternedStr> = None;
        let mut any_na = false;
        for v in &vals {
            if *v == na_str {
                any_na = true;
                continue;
            }
            seen = Some(match seen {
                None => *v,
                Some(cur) => {
                    let cur_text = interner.string_text(cur);
                    let v_text = interner.string_text(*v);
                    let better = if op == MIN {
                        v_text < cur_text
                    } else {
                        v_text > cur_text
                    };
                    if better { *v } else { cur }
                }
            });
        }
        if any_na && !na_rm {
            return Ok(heap.alloc(RObject::String(vec![na_str])));
        }
        if let Some(best) = seen {
            return Ok(heap.alloc(RObject::String(vec![best])));
        }
        // GNU's empty character extreme exactly as summary.c arranges: NA
        // with a warning whose message omits the min/max naming the real
        // lattice carries.
        let call = origin.warning_call(heap, interner, op);
        super::conditions::signal_warning_with_call(
            heap,
            interner,
            "no non-missing arguments, returning NA",
            caller_env,
            call,
        )?;
        return Ok(heap.alloc(RObject::String(vec![na_str])));
    }
    if op == PROD
        && let Some(RObject::Complex(values)) = heap.object(input)
    {
        let mut pr = 1.0f64;
        let mut pi = 0.0f64;
        for c in values {
            if na_rm && (c.r.is_nan() || c.i.is_nan()) {
                continue;
            }
            let nr = pr * c.r - pi * c.i;
            let ni = pr * c.i + pi * c.r;
            pr = nr;
            pi = ni;
        }
        return Ok(heap.alloc(RObject::Complex(vec![r_core::object::RComplex {
            r: pr,
            i: pi,
        }])));
    }
    // GNU type fidelity: integer/logical inputs fold in integer arithmetic
    // for sum/prod and preserve type for min/max; real inputs fold in real.
    if let Some(RObject::Integer(values)) | Some(RObject::Logical(values)) = heap.object(input) {
        // GNU's rprod accumulates integers in long double and always
        // answers a double, so products never wrap.
        if op == PROD {
            let mut product = 1.0f64;
            for &v in values {
                if v == r_core::object::NA_INTEGER {
                    if na_rm {
                        continue;
                    }
                    return Ok(heap.alloc(RObject::Real(vec![f64::from_bits(
                        r_core::object::NA_REAL_BITS,
                    )])));
                }
                product *= v as f64;
            }
            return Ok(heap.alloc(RObject::Real(vec![product])));
        }
        let mut values = Cow::Borrowed(values.as_slice());
        if values.contains(&r_core::object::NA_INTEGER) {
            if !na_rm {
                return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER])));
            }
            values.to_mut().retain(|v| *v != r_core::object::NA_INTEGER);
        }
        // GNU's empty-extreme lattice exactly — na.rm stripping every
        // element answering the real infinity exactly as the arrangement
        // arranges, the warning riding the no-non-missing condition.
        if values.is_empty() && (op == MIN || op == MAX) {
            warn_empty_extreme(heap, interner, op, caller_env, origin)?;
            let extreme = if op == MIN {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            return Ok(heap.alloc(RObject::Real(vec![extreme])));
        }
        let result: i32 = match op {
            MIN => values.iter().copied().fold(i32::MAX, i32::min),
            _ => values.iter().copied().fold(i32::MIN, i32::max),
        };
        return Ok(heap.alloc(RObject::Integer(vec![result])));
    }
    let mut values = match heap.object(input) {
        Some(RObject::Real(values)) => Cow::Borrowed(values.as_slice()),
        _ => Cow::Owned(reals_of_value(heap, input).map_err(RSignal::from)?),
    };
    if values.iter().any(|v| v.is_nan()) {
        if !na_rm {
            return Ok(heap.alloc(RObject::Real(vec![f64::from_bits(
                r_core::object::NA_REAL_BITS,
            )])));
        }
        values.to_mut().retain(|v| !v.is_nan());
    }
    let empty_extreme = values.is_empty() && matches!(op, MIN | MAX);
    let result = match op {
        PROD => values.iter().product(),
        MIN => values.iter().copied().fold(f64::INFINITY, f64::min),
        _ => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    };
    // GNU's empty-extreme warning exactly as the arrangement arranges.
    if empty_extreme {
        warn_empty_extreme(heap, interner, op, caller_env, origin)?;
    }
    Ok(heap.alloc(RObject::Real(vec![result])))
}

fn warn_empty_extreme(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    caller_env: ValueId,
    origin: ReductionCall,
) -> Result<(), RSignal> {
    let message = if op == MIN {
        "no non-missing arguments to min; returning Inf"
    } else {
        "no non-missing arguments to max; returning -Inf"
    };
    let call = origin.warning_call(heap, interner, op);
    super::conditions::signal_warning_with_call(heap, interner, message, caller_env, call)
}

/// GNU's SHALLOW_DUPLICATE_ATTRIB arrangement exactly — the result carries
/// the input's entire attribute chain: names, dim, dimnames, class, tsp,
/// and every custom attribute ride through the mathematical transformation
/// exactly as the oracle's math1/math2/do_abs epilogues arrange. rport's
/// attribute chains are persistent — writes rebuild the chain node-by-node
/// exactly as copy_with_attrib arranges — so sharing the chain reads
/// exactly as GNU's shallow duplication, neither side's later attribute
/// writes disturbing the other.
pub(crate) fn shallow_duplicate_attrib(
    heap: &mut Heap,
    result: ValueId,
    source: ValueId,
) -> ValueId {
    let chain = heap
        .get(source)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    result
}

/// GNU's math2 attribute arrangement exactly — the result carries the
/// entire attribute chain of whichever operand matches the recycled output
/// length, ties favoring the first operand exactly as FINISH_Math2's
/// `n == na` precedence arranges.
pub(crate) fn math2_attrib(
    heap: &mut Heap,
    result: ValueId,
    sa: ValueId,
    sb: ValueId,
    n: usize,
    na: usize,
    nb: usize,
) -> ValueId {
    if n == na {
        shallow_duplicate_attrib(heap, result, sa)
    } else if n == nb {
        shallow_duplicate_attrib(heap, result, sb)
    } else {
        result
    }
}

/// Elementwise unary math — `sqrt`/`exp`/`log`/`abs` over real-coerced
/// inputs. NA inputs yield NA outputs; domain behavior matches IEEE, which
/// is what GNU inherits from libm.
pub fn math_unary(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's Math-group attribute lattice exactly — the input's whole
    // attribute chain rides the result untouched exactly as math1's
    // SHALLOW_DUPLICATE_ATTRIB epilogue arranges.
    let input = eval_args(heap, interner, args, caller_env, 1)?[0];
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", op, args, caller_env, &[input])?
    {
        return Ok(value);
    }
    let result = math_unary_inner(heap, interner, op, args, input, caller_env)?;
    Ok(shallow_duplicate_attrib(heap, result, input))
}

/// Retain the original call, including aliases and unexpanded dots.
/// Internal adapters without a public call still need a synthetic head.
fn signal_nans_produced(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fname: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let current = heap.eval.primitive_call;
    let call = match heap.object(current) {
        Some(RObject::Language { car, .. })
            if !matches!(heap.object(*car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal") =>
        {
            current
        }
        _ => {
            let name = interner.intern_symbol(fname);
            let car = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
            heap.alloc(RObject::Language {
                car,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
    };
    crate::primitives::conditions::signal_warning_with_call(
        heap,
        interner,
        "NaNs produced",
        caller_env,
        call,
    )
}

/// C99/GNU complex inverse-trigonometric kernels used by complex.c. The
/// elementary forms follow Abramowitz & Stegun through hypot-stabilized
/// magnitudes; the z_ wrappers replace the library result exactly on GNU's
/// branch cuts rather than trusting host-signed-zero behavior.
fn complex_casin(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let x = z.r;
    let y = z.i;
    let t1 = 0.5 * (x + 1.0).hypot(y);
    let t2 = 0.5 * (x - 1.0).hypot(y);
    let alpha = t1 + t2;
    let mut ri = (alpha + (alpha * alpha - 1.0).sqrt()).ln();
    if y < 0.0 || (y == 0.0 && x > 1.0) {
        ri = -ri;
    }
    r_core::object::RComplex {
        r: (t1 - t2).asin(),
        i: ri,
    }
}

fn complex_zasin(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.i == 0.0 && z.r.abs() > 1.0 {
        let x = z.r;
        let t1 = 0.5 * (x + 1.0).abs();
        let t2 = 0.5 * (x - 1.0).abs();
        let alpha = t1 + t2;
        let mut ri = (alpha + (alpha * alpha - 1.0).sqrt()).ln();
        if x > 1.0 {
            ri = -ri;
        }
        return r_core::object::RComplex {
            r: (t1 - t2).asin(),
            i: ri,
        };
    }
    complex_casin(z)
}

fn complex_zacos(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.i == 0.0 && z.r.abs() > 1.0 {
        let s = complex_zasin(z);
        return r_core::object::RComplex {
            r: std::f64::consts::FRAC_PI_2 - s.r,
            i: -s.i,
        };
    }
    let s = complex_casin(z);
    r_core::object::RComplex {
        r: std::f64::consts::FRAC_PI_2 - s.r,
        i: -s.i,
    }
}

fn complex_catan(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let x = z.r;
    let y = z.i;
    r_core::object::RComplex {
        r: 0.5 * (2.0 * x).atan2(1.0 - x * x - y * y),
        i: 0.25 * ((x * x + (y + 1.0) * (y + 1.0)) / (x * x + (y - 1.0) * (y - 1.0))).ln(),
    }
}

fn complex_zatan(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.r == 0.0 && z.i.abs() > 1.0 {
        let y = z.i;
        return r_core::object::RComplex {
            r: if y > 0.0 {
                std::f64::consts::FRAC_PI_2
            } else {
                -std::f64::consts::FRAC_PI_2
            },
            i: 0.25 * (((y + 1.0) * (y + 1.0)) / ((y - 1.0) * (y - 1.0))).ln(),
        };
    }
    complex_catan(z)
}

// Compute the larger component without cancellation, then use
// 2*Re(w)*Im(w) = Im(z). Scaling avoids squaring extreme inputs.
fn complex_sqrt(z: r_core::object::RComplex) -> r_core::object::RComplex {
    use r_core::object::RComplex;
    let (x, y) = (z.r, z.i);
    if y.is_infinite() {
        return RComplex {
            r: f64::INFINITY,
            i: y,
        };
    }
    if x.is_infinite() {
        let small = if y.is_nan() { f64::NAN } else { 0.0 };
        return if x > 0.0 {
            RComplex {
                r: x,
                i: small.copysign(y),
            }
        } else {
            RComplex {
                r: small,
                i: f64::INFINITY.copysign(y),
            }
        };
    }
    if y == 0.0 && !x.is_nan() {
        return if x < 0.0 {
            RComplex {
                r: 0.0,
                i: (-x).sqrt().copysign(y),
            }
        } else {
            RComplex {
                r: x.abs().sqrt(),
                i: y,
            }
        };
    }
    let scale = x.abs().max(y.abs());
    let (a, b, factor) = if scale > f64::MAX / 4.0 {
        (x * 0.25, y * 0.25, 2.0)
    } else if scale < f64::MIN_POSITIVE * 2.0 {
        (
            x * 2.0_f64.powi(54),
            y * 2.0_f64.powi(54),
            2.0_f64.powi(-27),
        )
    } else {
        (x, y, 1.0)
    };
    let large = factor * ((a.hypot(b) + a.abs()) * 0.5).sqrt();
    let small = y / (2.0 * large);
    if x < 0.0 {
        RComplex {
            r: small.abs(),
            i: large.copysign(y),
        }
    } else {
        RComplex { r: large, i: small }
    }
}

fn complex_zacosh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let w = complex_zacos(z);
    r_core::object::RComplex { r: -w.i, i: w.r }
}

fn complex_zasinh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let rotated = r_core::object::RComplex { r: -z.i, i: z.r };
    let w = complex_zasin(rotated);
    r_core::object::RComplex { r: w.i, i: -w.r }
}

fn complex_zatanh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let rotated = r_core::object::RComplex { r: -z.i, i: z.r };
    let w = complex_zatan(rotated);
    r_core::object::RComplex { r: w.i, i: -w.r }
}

/// Binary exponent exactly as C99 logb for finite nonzero doubles,
/// including the normalized exponent of a subnormal's leading bit.
fn logb_finite_nonzero(x: f64) -> f64 {
    let bits = x.abs().to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    if biased != 0 {
        return (biased - 1023) as f64;
    }
    let mantissa = bits & ((1u64 << 52) - 1);
    let highest = 63 - mantissa.leading_zeros() as i32;
    (highest - 1074) as f64
}

/// GNU nmath/fround.c compares the two representable decimal endpoints,
/// resolving equal distances toward the even multiple. Both fround and
/// fprec use R_pow_di's binary64 multiplication order for each scale.
fn fround_gnu(x: f64, digits: f64) -> f64 {
    const MAX_DIGITS: i32 = 308 + 15;
    const MAX10E: i32 = 308;
    if x.is_nan() || digits.is_nan() {
        let na_bits = r_core::object::NA_REAL_BITS;
        if x.to_bits() == na_bits || digits.to_bits() == na_bits {
            return f64::from_bits(na_bits);
        }
        return x + digits;
    }
    if !x.is_finite() {
        return x;
    }
    if digits > MAX_DIGITS as f64 || x == 0.0 {
        return x;
    }
    if digits < -(MAX10E as f64) {
        return 0.0;
    }
    if digits == 0.0 {
        return x.round_ties_even();
    }
    let dig = (digits + 0.5).floor() as i32;
    let negative = x < 0.0;
    let ax = x.abs();
    // M_LOG10_2 * (0.5 + logb(x)), the inexpensive lower-bound-shaped
    // logarithm used only for fround's no-rounding-needed predicate.
    let l10x = std::f64::consts::LOG10_2 * (0.5 + logb_finite_nonzero(ax));
    if l10x + dig as f64 > 15.0 {
        return x;
    }
    let (pow10, p10, x10) = if dig <= MAX10E {
        let pow10 = pow_di(10.0, dig);
        (pow10, 1.0, ax * pow10)
    } else {
        let e10 = dig - MAX10E;
        let p10 = pow_di(10.0, e10);
        let pow10 = pow_di(10.0, MAX10E);
        (pow10, p10, (ax * pow10) * p10)
    };
    let i10 = x10.floor();
    let xd = i10 / pow10 / p10;
    let xu = x10.ceil() / pow10 / p10;
    let du = xu - ax;
    let dd = ax - xd;
    let rounded = if du < dd || ((i10 % 2.0).abs() == 1.0 && du == dd) {
        xu
    } else {
        xd
    };
    if negative { -rounded } else { rounded }
}

fn math_unary_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    input: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's complex mathematics exactly: abs answers the modulus as a
    // real vector; sqrt/exp/log evaluate their principal branches in the
    // complex plane — exp(z) = e^re·(cos im + i·sin im), log the
    // principal logarithm, sqrt the principal root.
    if let Some(RObject::Complex(vals)) = heap.object(input) {
        let vals = vals.clone();
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let is_na = |z: &r_core::object::RComplex| {
            z.r.to_bits() == r_core::object::NA_REAL_BITS
                || z.i.to_bits() == r_core::object::NA_REAL_BITS
        };
        if op == ABS {
            let out: Vec<f64> = vals
                .iter()
                .map(|z| if is_na(z) { na } else { z.r.hypot(z.i) })
                .collect();
            return Ok(heap.alloc(RObject::Real(out)));
        }
        let out: Vec<r_core::object::RComplex> = vals
            .iter()
            .map(|z| {
                if is_na(z) {
                    r_core::object::RComplex { r: na, i: na }
                } else {
                    match op {
                        EXP => {
                            let m = z.r.exp();
                            if z.i == 0.0 || z.r == f64::NEG_INFINITY {
                                return r_core::object::RComplex {
                                    r: m * if z.i.is_finite() { z.i.cos() } else { 1.0 },
                                    i: if z.i.is_finite() {
                                        0.0f64.copysign(z.i.sin())
                                    } else {
                                        0.0
                                    },
                                };
                            }
                            if z.r == f64::INFINITY && !z.i.is_finite() {
                                return r_core::object::RComplex { r: m, i: f64::NAN };
                            }
                            r_core::object::RComplex {
                                r: m * z.i.cos(),
                                i: m * z.i.sin(),
                            }
                        }
                        LOG => r_core::object::RComplex {
                            r: complex_ops::log_abs(*z),
                            i: z.i.atan2(z.r),
                        },
                        SQRT => complex_sqrt(*z),
                        ACOSH => complex_zacosh(*z),
                        ASINH => complex_zasinh(*z),
                        ATANH => complex_zatanh(*z),
                        _ => r_core::object::RComplex { r: na, i: na },
                    }
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    // GNU's math validation lattice exactly — non-numeric operands raise
    // the mathematical-function message exactly as the math dispatch
    // arranges.
    let math_valid = matches!(
        heap.object(input),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    if !math_valid {
        return Err(RSignal::Error(EvalError::TypeError(
            "non-numeric argument to mathematical function",
        )));
    }
    let values = reals_of_value(heap, input).map_err(RSignal::from)?;
    let out: Vec<f64> = values
        .iter()
        .map(|v| {
            // GNU's math1 loop preserves incoming NaN payloads exactly and
            // only NA inputs canonicalize to NA — `ISNAN(x)` guarding the
            // copyback there covers both because NA is one particular NaN
            // payload. Distinguishing the bit pattern here keeps ordinary
            // NaN from collapsing into NA.
            if v.to_bits() == r_core::object::NA_REAL_BITS {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                match op {
                    SQRT => v.sqrt(),
                    #[cfg(target_arch = "wasm32")]
                    EXP => r_math::wasm_real::exp(*v),
                    #[cfg(not(target_arch = "wasm32"))]
                    EXP => v.exp(),
                    LOG => v.ln(),
                    FLOOR => v.floor(),
                    CEILING => v.ceil(),
                    TRUNC => v.trunc(),
                    EXPM1 => v.exp_m1(),
                    LOG1P => v.ln_1p(),
                    ACOSH => v.acosh(),
                    ASINH => v.asinh(),
                    ATANH => v.atanh(),
                    COSPI => cospi_exact(*v),
                    SINPI => sinpi_exact(*v),
                    TANPI => tanpi_exact(*v),
                    _ => v.abs(),
                }
            }
        })
        .collect();
    // GNU's domain warning exactly: a NaN produced from non-NaN input
    // raises "NaNs produced" — the deferred attribution reconstructing
    // the primitive call from its raw argument syntax exactly as
    // findCall answers it.
    let na_bits = r_core::object::NA_REAL_BITS;
    let produced = out.iter().any(|v| v.is_nan() && v.to_bits() != na_bits)
        && values.iter().enumerate().any(|(i, v)| {
            !v.is_nan()
                && out
                    .get(i)
                    .map(|o| o.is_nan() && o.to_bits() != na_bits)
                    .unwrap_or(false)
        });
    if produced {
        let fname = match op {
            SQRT => "sqrt",
            LOG => "log",
            EXP => "exp",
            ACOSH => "acosh",
            ASINH => "asinh",
            ATANH => "atanh",
            COSPI => "cospi",
            SINPI => "sinpi",
            TANPI => "tanpi",
            EXPM1 => "expm1",
            LOG1P => "log1p",
            FLOOR => "floor",
            CEILING => "ceiling",
            TRUNC => "trunc",
            _ => "abs",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    // GNU type fidelity: abs of an integer vector stays integer; the
    // transcendental functions always produce real.
    if op == ABS
        && matches!(
            heap.object(input),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        )
    {
        let ints: Vec<i32> = out
            .iter()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    *v as i32
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Integer(ints)));
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `x[[i]]` — exact extraction of a single element. Unlike `[`, extraction
/// unboxes list elements (the element itself, not a length-one list) and
/// out-of-range positive indices are errors in GNU, not NA padding.
/// Negative indices count exclusion-invariant positions exactly as GNU's
/// scalar negative subscript — the slice supports positive indices and
/// documents the negative case as future work.
/// The shared droplevels arrangement exactly — unused levels vanish and
/// integer codes compact down, names and class surviving untouched.
pub fn droplevels_impl(heap: &mut Heap, interner: &mut SymbolInterner, x: ValueId) -> EvalResult {
    let levels = match get_attrib(heap, interner, x, "levels") {
        Some(id) => string_vec(heap, interner, id),
        None => return Ok(x),
    };
    let codes: Vec<i32> = match heap.object(x) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Ok(x),
    };
    let mut used = vec![false; levels.len()];
    for &c in &codes {
        if c != r_core::object::NA_INTEGER {
            let slot = usize::try_from(c)
                .ok()
                .and_then(|v| v.checked_sub(1))
                .and_then(|i| used.get_mut(i))
                .ok_or(EvalError::TypeError("malformed factor"))?;
            *slot = true;
        }
    }
    let mut remap = vec![0i32; levels.len()];
    let mut next = 1i32;
    let mut kept: Vec<String> = Vec::new();
    for (i, lv) in levels.iter().enumerate() {
        if used[i] {
            remap[i] = next;
            next += 1;
            kept.push(lv.clone());
        }
    }
    // factor(y, exclude=NULL) also creates a trailing NA level when
    // indexing introduced missing codes and the old NA level was unused.
    if codes.contains(&r_core::object::NA_INTEGER)
        && levels.iter().any(|lv| lv == "\0NA")
        && !kept.iter().any(|lv| lv == "\0NA")
    {
        kept.push("\0NA".to_owned());
    }
    // GNU's NA-level recoding exactly — when the kept levels carry an NA
    // entry, missing values code to that level's index exactly as the
    // re-factoring match arranges, rather than remaining bare NA codes.
    let na_level_index: Option<i32> = kept
        .iter()
        .position(|lv| lv == "\0NA")
        .map(|pos| (pos + 1) as i32);
    let new_codes: Vec<i32> = codes
        .iter()
        .map(|&c| {
            if c == r_core::object::NA_INTEGER {
                na_level_index.unwrap_or(c)
            } else {
                remap[(c - 1) as usize]
            }
        })
        .collect();
    let result = heap.alloc(RObject::Integer(new_codes));
    let mut result = result;
    if let Some(names) = get_attrib(heap, interner, x, "names") {
        result = copy_with_attrib(heap, interner, result, "names", names)?;
    }
    let interned: Vec<_> = kept.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    result = copy_with_attrib(heap, interner, result, "levels", levels_obj)?;
    if let Some(class) = get_attrib(heap, interner, x, "class") {
        result = copy_with_attrib(heap, interner, result, "class", class)?;
    }
    Ok(result)
}

/// Numeric contents of a vector as doubles — the extraction the statistics
/// share. Logicals and integers coerce up exactly as GNU's as-double.
pub fn numerics_of(heap: &Heap, value: ValueId) -> Result<Vec<f64>, EvalError> {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    match heap.object(value) {
        Some(RObject::Real(v)) => Ok(v.clone()),
        Some(RObject::Integer(v)) => Ok(v
            .iter()
            .map(|x| {
                if *x == r_core::object::NA_INTEGER {
                    na
                } else {
                    *x as f64
                }
            })
            .collect()),
        Some(RObject::Logical(v)) => Ok(v
            .iter()
            .map(|x| {
                if *x == r_core::object::NA_INTEGER {
                    na
                } else {
                    *x as f64
                }
            })
            .collect()),
        _ => Err(EvalError::TypeError("statistic requires numeric")),
    }
}

/// `mean`/`var`/`sd`/`median` with GNU's na.rm handling: absent or FALSE,
/// any NA poisons the result to NA; TRUE drops NA positions first. The
/// na.rm argument resolves tagged or positional.
/// GNU real_mean exactly on platforms where long double is double (the
/// reference macOS/Linux aarch64 lattice): first-pass mean, overflow
/// rescaling, then the mean-centered correction pass.
fn gnu_real_mean_exact(xs: &[f64]) -> f64 {
    if USE_EXTENDED && let Some(mean) = Extended::corrected_mean(xs) {
        return mean;
    }
    // GNU's two-pass real mean discards a non-finite first pass and then
    // rescans with scaled terms. That makes the first NaN-payload input
    // decisive: an R NA must survive as the NA payload rather than being
    // canonicalized into a plain NaN by the floating-point fold, while an
    // earlier ordinary NaN remains ordinary even when a later element is
    // NA. Preserve that ordered payload lattice explicitly instead of
    // relying on hardware NaN propagation through Rust's `+` lowering.
    if let Some(missing) = xs.iter().copied().find(|value| value.is_nan()) {
        return missing;
    }
    let n = xs.len() as f64;
    let mut total = 0.0f64;
    for x in xs {
        total += *x;
    }
    if total.is_nan() {
        return total;
    }
    let finite_total = total.is_finite();
    let mut mean = if finite_total {
        total / n
    } else {
        let mut scaled = 0.0f64;
        for x in xs {
            scaled += *x / n;
        }
        scaled
    };
    if finite_total && mean.is_finite() {
        let mut correction = 0.0f64;
        for x in xs {
            correction += *x - mean;
        }
        mean += correction / n;
    } else if mean.is_finite() {
        let mut correction = 0.0f64;
        for x in xs {
            correction += (*x - mean) / n;
        }
        mean += correction;
    }
    mean
}

/// GNU complex_mean exactly: independent component means followed by the
/// finite-component correction pass. Unlike the real mean's rescaling
/// lattice, the complex component fold lets an R NA payload win over an
/// ordinary NaN in the same component regardless of order; preserve that
/// distinction before Rust arithmetic canonicalizes the payload.
fn gnu_complex_mean_exact(vals: &[r_core::object::RComplex]) -> r_core::object::RComplex {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let mut re_missing: Option<f64> = None;
    let mut im_missing: Option<f64> = None;
    for z in vals {
        if z.r.to_bits() == r_core::object::NA_REAL_BITS {
            re_missing = Some(na);
        } else if re_missing.is_none() && z.r.is_nan() {
            re_missing = Some(z.r);
        }
        if z.i.to_bits() == r_core::object::NA_REAL_BITS {
            im_missing = Some(na);
        } else if im_missing.is_none() && z.i.is_nan() {
            im_missing = Some(z.i);
        }
    }
    let n = vals.len() as f64;
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for z in vals {
        re += z.r;
        im += z.i;
    }
    re /= n;
    im /= n;
    if re_missing.is_some() || im_missing.is_some() {
        return r_core::object::RComplex {
            r: re_missing.unwrap_or(re),
            i: im_missing.unwrap_or(im),
        };
    }
    if re.is_finite() && im.is_finite() {
        let mut re_correction = 0.0f64;
        let mut im_correction = 0.0f64;
        for z in vals {
            re_correction += z.r - re;
            im_correction += z.i - im;
        }
        re += re_correction / n;
        im += im_correction / n;
    }
    r_core::object::RComplex { r: re, i: im }
}

pub fn stat_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let input = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("statistic requires input"))?;
    let na_rm = match named
        .iter()
        .find(|(n, _)| n == "na.rm")
        .map(|(_, v)| *v)
        .or_else(|| positional.get(1).copied())
    {
        Some(flag) => matches!(
            heap.object(flag),
            Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
        ),
        None => false,
    };
    // GNU's covariance discipline exactly: a matrix input to var answers
    // the column-covariance matrix rather than a scalar — the entrywise
    // mean-centered cross-products with the m-1 divisor, dimensioned n×n
    // as GNU's cov arranges.
    if op == VAR {
        let dim = get_attrib(heap, interner, input, "dim").and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            _ => None,
        });
        if let Some((rows, cols)) = dim
            && rows > 1
            && cols > 0
        {
            let flat = numerics_of(heap, input).map_err(RSignal::from)?;
            if flat.len() == rows * cols {
                // Column-major exactly as R matrices store.
                let col =
                    |j: usize| -> Vec<f64> { (0..rows).map(|i| flat[i + j * rows]).collect() };
                let cols_data: Vec<Vec<f64>> = (0..cols).map(col).collect();
                let means: Vec<f64> = cols_data
                    .iter()
                    .map(|c| c.iter().sum::<f64>() / rows as f64)
                    .collect();
                let mut entries = vec![0.0f64; cols * cols];
                for a in 0..cols {
                    for b in 0..cols {
                        let mut acc = 0.0f64;
                        for (&xa, &xb) in cols_data[a].iter().zip(&cols_data[b]) {
                            acc += (xa - means[a]) * (xb - means[b]);
                        }
                        entries[a + b * cols] = acc / (rows as f64 - 1.0);
                    }
                }
                let result = heap.alloc(RObject::Real(entries));
                let dim_vec = heap.alloc(RObject::Integer(vec![cols as i32, cols as i32]));
                return copy_with_attrib(heap, interner, result, "dim", dim_vec)
                    .map_err(RSignal::from);
            }
        }
    }
    if op == MEAN {
        let na_int = r_core::object::NA_INTEGER;
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        return match heap.object(input) {
            Some(RObject::Complex(values)) => {
                let mean = gnu_complex_mean_exact(values);
                Ok(heap.alloc(RObject::Complex(vec![mean])))
            }
            Some(RObject::Real(values)) => {
                let mean = gnu_real_mean_exact(values);
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            Some(RObject::Integer(values) | RObject::Logical(values)) => {
                let mean = if values.contains(&na_int) {
                    na
                } else {
                    values.iter().map(|&x| f64::from(x)).sum::<f64>() / values.len() as f64
                };
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            // A compact integer sequence has unit stride and no missing
            // elements. Its midpoint is exact even across the i32 range.
            Some(RObject::Altrep(provider)) => {
                let mean = provider
                    .compact_integer_sequence()
                    .ok_or(EvalError::TypeError(
                        "mean requires numeric or logical data",
                    ))?
                    .bounds()
                    .map_or(f64::NAN, |(lo, hi)| (f64::from(lo) + f64::from(hi)) / 2.0);
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            _ => Err(EvalError::TypeError("mean requires numeric or logical data").into()),
        };
    }
    let mut xs = numerics_of(heap, input).map_err(RSignal::from)?;
    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
    let any_na = xs.iter().any(|v| v.is_nan());
    if any_na && !na_rm {
        return Ok(heap.alloc(RObject::Real(vec![na_real])));
    }
    xs.retain(|v| !v.is_nan());
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![na_real])));
    }
    let result = match op {
        VAR => {
            // GNU's sample variance with the mean-centered two-pass form.
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            xs.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (xs.len() as f64 - 1.0)
        }
        SD => {
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            (xs.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (xs.len() as f64 - 1.0))
                .sqrt()
        }
        _ => {
            // GNU's median: mean of the two central order statistics for
            // even lengths.
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = xs.len();
            if n % 2 == 1 {
                xs[n / 2]
            } else {
                (xs[n / 2 - 1] + xs[n / 2]) / 2.0
            }
        }
    };
    Ok(heap.alloc(RObject::Real(vec![result])))
}

/// `is.na(x)` — elementwise NA detection across the atomic types.
pub fn is_na_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let na_int = r_core::object::NA_INTEGER;
    let non_vec_type: Option<&'static str> = match heap.object(value) {
        Some(RObject::Expression(_)) => Some("expression"),
        Some(RObject::Language { .. }) => Some("language"),
        Some(RObject::Symbol { .. }) => Some("symbol"),
        Some(RObject::Closure { .. }) => Some("closure"),
        Some(RObject::Primitive(id)) => Some(id.type_name()),
        Some(RObject::Environment { .. }) => Some("environment"),
        _ => None,
    };
    if let Some(ty) = non_vec_type {
        let msg = format!("is.na() applied to non-(list or vector) of type '{ty}'");
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap, interner, &msg, caller_env, call,
        )?;
    }
    let out: Vec<i32> = match heap.object(value) {
        Some(RObject::Logical(v)) => v.iter().map(|x| (*x == na_int) as i32).collect(),
        Some(RObject::Integer(v)) => v.iter().map(|x| (*x == na_int) as i32).collect(),
        Some(RObject::Real(v)) => v.iter().map(|x| x.is_nan() as i32).collect(),
        // GNU's complex missingness exactly: either component's NA or
        // NaN marks the element — the missing complex poisons wholly.
        Some(RObject::Complex(v)) => v
            .iter()
            .map(|z| (z.r.is_nan() || z.i.is_nan()) as i32)
            .collect(),
        Some(RObject::String(v)) => v
            .iter()
            .map(|x| (interner.string_text(*x) == "\0NA") as i32)
            .collect(),
        Some(RObject::Nil) | Some(RObject::Environment { .. }) => Vec::new(),
        None if value == ValueId::NIL => Vec::new(),
        Some(RObject::Raw(v)) => vec![0; v.len()],
        Some(RObject::Expression(items)) => vec![0; items.len()],
        // Classed objects have already gone through is.na dispatch.
        Some(RObject::List(items)) => items
            .iter()
            .map(|&item| match heap.object(item) {
                Some(RObject::Logical(v)) | Some(RObject::Integer(v)) if v.len() == 1 => {
                    (v[0] == r_core::object::NA_INTEGER) as i32
                }
                Some(RObject::Real(v)) if v.len() == 1 => v[0].is_nan() as i32,
                Some(RObject::Complex(v)) if v.len() == 1 => {
                    (v[0].r.is_nan() || v[0].i.is_nan()) as i32
                }
                Some(RObject::String(v)) if v.len() == 1 => {
                    (interner.string_text(v[0]) == "\0NA") as i32
                }
                _ => 0,
            })
            .collect(),
        Some(RObject::Pairlist { .. }) => {
            let mut flags = Vec::new();
            let mut cursor = value;
            while let Some((car, cdr, _)) = pairlist_parts(heap, cursor) {
                let is_scalar_na = match heap.object(car) {
                    Some(RObject::Logical(v)) | Some(RObject::Integer(v)) if v.len() == 1 => {
                        v[0] == r_core::object::NA_INTEGER
                    }
                    Some(RObject::Real(v)) if v.len() == 1 => v[0].is_nan(),
                    Some(RObject::Complex(v)) if v.len() == 1 => v[0].r.is_nan() || v[0].i.is_nan(),
                    Some(RObject::String(v)) if v.len() == 1 => {
                        interner.string_text(v[0]) == "\0NA"
                    }
                    _ => false,
                };
                flags.push(is_scalar_na as i32);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            flags
        }
        _ => vec![0],
    };
    // GNU's attribute lattice exactly — names, dim and dimnames riding
    // the logical result on atomic input, unrelated attributes never
    // copying.
    let mut result = heap.alloc(RObject::Logical(out));
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, value, attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

/// Numeric inputs gain an imaginary zero, including missing real values.
pub fn as_complex_vec(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::object::RComplex>, EvalError> {
    as_complex_vec_checked(heap, interner, value, &mut false)
}

pub(super) fn as_complex_vec_checked(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    invalid: &mut bool,
) -> Result<Vec<r_core::object::RComplex>, EvalError> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};
    match heap.object(value) {
        Some(RObject::Complex(vals)) => Ok(vals.clone()),
        Some(RObject::Real(vals)) => Ok(vals.iter().map(|&r| RComplex { r, i: 0.0 }).collect()),
        Some(RObject::Integer(vals) | RObject::Logical(vals)) => Ok(vals
            .iter()
            .map(|&n| RComplex {
                r: if n == NA_INTEGER {
                    f64::from_bits(NA_REAL_BITS)
                } else {
                    f64::from(n)
                },
                i: 0.0,
            })
            .collect()),
        Some(RObject::Raw(vals)) => Ok(vals
            .iter()
            .map(|&v| RComplex {
                r: v as f64,
                i: 0.0,
            })
            .collect()),
        Some(RObject::String(vals)) => Ok(vals
            .iter()
            .map(|&v| coercion::complex_from_text(interner.string_text(v), invalid))
            .collect()),
        Some(RObject::Nil) => Ok(Vec::new()),
        Some(RObject::List(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let sub = as_complex_vec_checked(heap, interner, *item, invalid)?;
                if sub.len() != 1 {
                    return Err(EvalError::Condition(
                        "'list' object cannot be coerced to type 'complex'".to_string(),
                    ));
                }
                out.push(sub[0]);
            }
            Ok(out)
        }
        None if value == ValueId::NIL => Ok(Vec::new()),
        _ => Err(EvalError::TypeError(
            "non-numeric argument to binary operator",
        )),
    }
}

/// Is this complex element NA — either part carrying GNU's NA payload.
pub fn complex_na(z: r_core::object::RComplex) -> bool {
    r_core::object::is_na_real(z.r) || r_core::object::is_na_real(z.i)
}

/// Binary arithmetic preserves partially missing components and recycles
/// only when both operands have at least one element.
pub fn complex_arithmetic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    a_id: ValueId,
    b_id: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let a = as_complex_vec(heap, interner, a_id)?;
    let b = as_complex_vec(heap, interner, b_id)?;
    let folded = match op {
        ADD => fold_recycled(&a, &b, |x, y| RComplex {
            r: x.r + y.r,
            i: x.i + y.i,
        }),
        SUB => fold_recycled(&a, &b, |x, y| RComplex {
            r: x.r - y.r,
            i: x.i - y.i,
        }),
        MUL => fold_recycled(&a, &b, complex_ops::multiply),
        DIV => fold_recycled(&a, &b, complex_ops::divide),
        POW => fold_recycled(&a, &b, complex_ops::power),
        _ if a.is_empty() || b.is_empty() => Vec::new(),
        _ => return Err(EvalError::TypeError("unimplemented complex operation").into()),
    };
    let result = heap.alloc(RObject::Complex(folded));
    Ok(propagate_arithmetic_attributes(
        heap, interner, a_id, b_id, result,
    ))
}

/// Lenient positional collection: up to `max` arguments in call order,
/// named or not — the caller interprets positions. GNU's exact matching
/// of trailing named flags rides along positionally here because every
/// consumer reads trailing slots with their own defaults.
pub fn eval_args_up_to(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    max: usize,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    while operands.len() < max {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        if car == ValueId::MISSING {
            break;
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        operands.push(force_if_promise(heap, interner, evaluated)?);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(operands)
}

/// sign — the signum as double throughout exactly as GNU: even integer
/// input yields double output, NA propagates.
pub fn sign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_math1 case 4 exactly — sign is a member of the Math group
    // lattice: the group method dispatches first, the input's entire
    // attribute chain riding the result exactly as math1's
    // SHALLOW_DUPLICATE_ATTRIB epilogue arranges.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", SIGN, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    // GNU's validation lattice exactly as do_math1 arranges — complex
    // operands refuse through the cmathfuns gate, non-numeric operands
    // raising the mathematical-function message verbatim.
    if matches!(heap.object(operands[0]), Some(RObject::Complex(_))) {
        return Err(EvalError::TypeError("unimplemented complex function").into());
    }
    let sign_valid = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    if !sign_valid {
        return Err(EvalError::TypeError("non-numeric argument to mathematical function").into());
    }
    let values = numeric_vector(heap, operands[0]);
    let out: Vec<f64> = values
        .iter()
        .map(|&v| {
            if v.is_nan() {
                v
            } else if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    Ok(shallow_duplicate_attrib(heap, result, operands[0]))
}

// In seq.c the scaled interpolation is a single C expression, unlike
// seq.default's separate vector multiply and add. The pinned arm64 build
// contracts it to an FMA, including at cancellation near zero.
fn scaled_seq_point(start: f64, step: f64, index: usize) -> f64 {
    let x = start / 4.0;
    let by = step / 4.0;
    let i = index as f64;
    let value = if cfg!(any(target_arch = "aarch64", target_feature = "fma")) {
        i.mul_add(by, x)
    } else {
        x + i * by
    };
    value * 4.0
}

/// seq.int — GNU's three forms relevant here: (from, to, by) stepped
/// sequences and the single-argument form descending to seq_len behavior.
pub fn seq_int_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's seq.int is internally generic on methods for "seq" (not
    // "seq.int"): the first supplied argument probes seq.<class> before
    // the primitive sequence lattice binds the same promise cells.
    let probe = dispatch_or_eval_probe(heap, interner, "seq", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let bound = bind_formals(
        heap,
        interner,
        probe.promised_args,
        caller_env,
        &["from", "to", "by", "length.out", "along.with"],
    )?;
    let val_len = |heap: &Heap, id: ValueId| -> usize {
        if id == ValueId::NIL || id == ValueId::EMPTY_ENV {
            return 0;
        }
        match heap.object(id) {
            Some(RObject::Nil) => 0,
            Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => v.len(),
            Some(RObject::Real(v)) => v.len(),
            Some(RObject::Complex(v)) => v.len(),
            Some(RObject::String(v)) => v.len(),
            Some(RObject::Raw(v)) => v.len(),
            Some(RObject::List(v)) | Some(RObject::Expression(v)) => v.len(),
            None => 0,
            _ => 1,
        }
    };
    if let Some(by_id) = bound[2]
        && val_len(heap, by_id) != 1
    {
        return Err(EvalError::Condition("'by' must be of length 1".to_string()).into());
    }
    let in_i32 = |v: f64| v.fract() == 0.0 && v >= (i32::MIN + 1) as f64 && v <= i32::MAX as f64;
    let by_given = bound[2].is_some();
    // GNU do_seq selects the length-specified branches before considering
    // the step ratio. A zero step then denotes a constant sequence.
    let length_out = bound[4]
        .map(|v| vector_length(heap, v).unwrap_or_else(|| val_len(heap, v)) as f64)
        .or_else(|| {
            bound[3]
                .filter(|&id| id != ValueId::NIL)
                .map(|v| first_real(heap, v).unwrap_or(f64::NAN))
        });
    if let Some(length) = length_out {
        if !length.is_finite() {
            return Err(EvalError::TypeError("'length.out' must be a finite number").into());
        }
        if length <= -0.5 {
            return Err(EvalError::TypeError("'length.out' must be a non-negative number").into());
        }
        if length.ceil() >= (1u64 << 52) as f64 {
            return Err(EvalError::TypeError("result would be too long a vector").into());
        }
        let n = length.ceil() as usize;
        if n == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        if by_given && bound[0].is_some() && bound[1].is_some() {
            return Err(EvalError::TypeError("too many arguments").into());
        }
        let scalar = |index: usize, default: f64| {
            bound[index].map_or(default, |v| first_real(heap, v).unwrap_or(f64::NAN))
        };
        let start = scalar(0, 1.0);
        let end = scalar(1, 1.0);
        let by = scalar(2, 1.0);
        if !start.is_finite() {
            return Err(EvalError::TypeError("'from' must be a finite number").into());
        }
        if !end.is_finite() {
            return Err(EvalError::TypeError("'to' must be a finite number").into());
        }
        if !by.is_finite() {
            return Err(EvalError::TypeError("'by' must be a finite number").into());
        }
        let intervals = (n - 1) as f64;
        let backward = bound[1].is_some() && bound[0].is_none();
        let first = if backward {
            end - intervals * by
        } else {
            start
        };
        let last = if bound[1].is_some() {
            end
        } else {
            start + intervals * by
        };
        let interpolate = !by_given && bound[0].is_some() && bound[1].is_some();
        let delta = last - first;
        let step = if interpolate && n > 2 {
            if delta.is_finite() {
                delta / intervals
            } else {
                last / intervals - first / intervals
            }
        } else {
            by
        };
        let integer = in_i32(first) && in_i32(last) && in_i32(step);
        // Compute directly in the destination storage. Stepping backward
        // from the supplied endpoint avoids losing a low bit at the end.
        let at = |i: usize| {
            if backward {
                end - (n - 1 - i) as f64 * by
            } else if interpolate && i == 0 {
                first
            } else if interpolate && i == n - 1 {
                last
            } else if interpolate && !delta.is_finite() {
                scaled_seq_point(first, step, i)
            } else {
                first + i as f64 * step
            }
        };
        let bytes = if integer {
            size_of::<i32>()
        } else {
            size_of::<f64>()
        };
        heap.check_allocation(n, bytes)?;
        if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
            return Err(EvalError::TypeError("allocation is too large").into());
        }
        let result = if integer {
            RObject::Integer((0..n).map(|i| at(i) as i32).collect())
        } else {
            RObject::Real((0..n).map(at).collect())
        };
        return Ok(heap.alloc(result));
    }
    // No explicit length. GNU seq.c computes the interval count once,
    // then evaluates each point by index rather than accumulating steps.
    let scalar = |index: usize, name: &str| -> Result<f64, EvalError> {
        let Some(id) = bound[index] else {
            return Ok(1.0);
        };
        if vector_length(heap, id) != Some(1) {
            return Err(EvalError::Condition(format!(
                "'{name}' must be of length 1"
            )));
        }
        let number = match heap.object(id) {
            Some(RObject::String(v)) => {
                parse_gnu_double(interner.string_text(v[0]).trim()).unwrap_or(f64::NAN)
            }
            Some(RObject::Complex(v)) => v[0].r,
            Some(RObject::Logical(v)) if v[0] == r_core::object::NA_INTEGER => f64::NAN,
            _ => first_real(heap, id).unwrap_or(f64::NAN),
        };
        if index != 2 && !number.is_finite() {
            return Err(EvalError::Condition(format!(
                "'{name}' must be a finite number"
            )));
        }
        Ok(number)
    };
    if let Some(id) = bound[0]
        && bound[1..].iter().all(Option::is_none)
    {
        let len = vector_length(heap, id).unwrap_or_else(|| val_len(heap, id));
        if len == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        let end = if len == 1
            && matches!(
                heap.object(id),
                Some(RObject::Real(_) | RObject::Integer(_))
            ) {
            scalar(0, "from")?
        } else {
            len as f64
        };
        return vectors::seq_colon(heap, 1.0, end);
    }
    let start = scalar(0, "from")?;
    let end = scalar(1, "to")?;
    if !by_given {
        return vectors::seq_colon(heap, start, end);
    }
    let delta = end - start;
    if delta == 0.0
        && end == 0.0
        && let Some(to) = bound[1]
    {
        return Ok(to);
    }
    let by = scalar(2, "by")?;
    if (by == 1.0 && delta > 0.0) || (by == -1.0 && delta < 0.0) {
        return vectors::seq_colon(heap, start, end);
    }
    let steps = if delta.is_finite() {
        delta / by
    } else {
        end / by - start / by
    };
    let first =
        |heap: &mut Heap| bound[0].unwrap_or_else(|| heap.alloc(RObject::Real(vec![start])));
    if !steps.is_finite() {
        if delta == 0.0 && by == 0.0 {
            return Ok(first(heap));
        }
        return Err(EvalError::TypeError("invalid '(to - from)/by'").into());
    }
    if delta.is_finite() && delta.abs() / start.abs().max(end.abs()) < 100.0 * f64::EPSILON {
        return Ok(first(heap));
    }
    const FEPS: f64 = 1e-10;
    let max_steps = if usize::BITS > 32 { 100.0 } else { 1.0 } * f64::from(i32::MAX);
    if steps > max_steps {
        return Err(EvalError::TypeError("'by' argument is much too small").into());
    }
    if steps < -FEPS {
        return Err(EvalError::TypeError("wrong sign in 'by' argument").into());
    }
    let integer = bound[..3]
        .iter()
        .flatten()
        .all(|&id| matches!(heap.object(id), Some(RObject::Integer(_))));
    let last = if integer { steps } else { steps + FEPS } as usize;
    let n = last + 1;
    let size = if integer {
        size_of::<i32>()
    } else {
        size_of::<f64>()
    };
    heap.check_allocation(n, size)?;
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    if integer {
        let values = (0..n).map(|i| (start + i as f64 * by) as i32).collect();
        return Ok(heap.alloc(RObject::Integer(values)));
    }
    let mut values: Vec<f64> = (0..n)
        .map(|i| {
            if delta.is_finite() {
                start + i as f64 * by
            } else {
                scaled_seq_point(start, by, i)
            }
        })
        .collect();
    if last > 0 && ((by > 0.0 && values[last] > end) || (by < 0.0 && values[last] < end)) {
        values[last] = end;
    }
    Ok(heap.alloc(RObject::Real(values)))
}

/// Summary methods on classed times wrap the unclassed range result with
/// the first argument's temporal attributes exactly as Summary.Date and
/// Summary.POSIXct arrange.
fn preserve_range_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    source: ValueId,
) -> Result<ValueId, RSignal> {
    let mut out = result;
    if let Some(class_attr) = get_attrib(heap, interner, source, "class") {
        out = copy_with_attrib(heap, interner, out, "class", class_attr)?;
    }
    if let Some(tzone) = get_attrib(heap, interner, source, "tzone") {
        out = copy_with_attrib(heap, interner, out, "tzone", tzone)?;
    }
    if let Some(units) = get_attrib(heap, interner, source, "units") {
        out = copy_with_attrib(heap, interner, out, "units", units)?;
    }
    Ok(out)
}

fn empty_range(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    origin: ReductionCall,
) -> EvalResult {
    warn_empty_extreme(heap, interner, MIN, caller_env, origin)?;
    warn_empty_extreme(heap, interner, MAX, caller_env, origin)?;
    Ok(heap.alloc(RObject::Real(vec![f64::INFINITY, f64::NEG_INFINITY])))
}

/// range(...) — min and max of the concatenated inputs as a two-element
/// vector, integer-typed for integer inputs exactly as GNU.
pub fn range_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args: Vec<ValueId> = Vec::new();
    let mut na_rm = false;
    let mut finite = false;
    let mut seen_na_rm = false;
    let mut seen_finite = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        evaluated_args.push(roots.protect(value));
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("na.rm") {
            if seen_na_rm {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(
                    heap,
                    interner,
                    if call == ValueId::NIL {
                        ValueId::NO_CALL
                    } else {
                        call
                    },
                );
                return Err(EvalError::TypeError(
                    "formal argument \"na.rm\" matched by multiple actual arguments",
                )
                .into());
            }
            seen_na_rm = true;
            na_rm = logical_scalar(heap, value);
        } else if tag_name.as_deref() == Some("finite") {
            if seen_finite {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(
                    heap,
                    interner,
                    if call == ValueId::NIL {
                        ValueId::NO_CALL
                    } else {
                        call
                    },
                );
                return Err(EvalError::TypeError(
                    "formal argument \"finite\" matched by multiple actual arguments",
                )
                .into());
            }
            seen_finite = true;
            finite = logical_scalar(heap, value);
        } else {
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if finite {
        na_rm = true;
    }
    // GNU's range is a Summary-group internal generic: method dispatch
    // follows argument evaluation and na.rm fixup, before the numeric
    // fallback interprets the concatenated inputs.
    if let Some(value) = dispatch::group_method(
        heap,
        interner,
        "Summary",
        RANGE_FN,
        args,
        caller_env,
        &evaluated_args,
    )? {
        return Ok(value);
    }
    // range.default concatenates via c(), which drops NULL arguments.
    // Keep them during Summary dispatch and omit them only in the fallback.
    inputs.retain(|&value| value != ValueId::NIL);
    for &input in &inputs {
        r_core::prim::materialize_operand(heap, input)?;
    }
    if inputs.is_empty() {
        return empty_range(heap, interner, caller_env, ReductionCall::OtherRange);
    }
    let source = inputs[0];
    if class_contains(heap, interner, source, "factor")
        || class_contains(heap, interner, source, "ordered")
    {
        return Err(EvalError::Condition("‘range’ not meaningful for factors".to_string()).into());
    }
    // range.default uses c(...) before the two reductions. In
    // particular a logical mixed with strings becomes "TRUE" or "FALSE".
    if inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::String(_))))
    {
        let mut text = Vec::new();
        for value in inputs {
            let chars = coercion::coerce_character(heap, interner, value)?;
            if let Some(RObject::String(values)) = heap.object(chars) {
                heap.check_allocation(
                    text.len().saturating_add(values.len()),
                    size_of::<r_core::intern::InternedStr>(),
                )?;
                text.extend_from_slice(values);
            }
        }
        let combined = roots.protect(heap.alloc(RObject::String(text)));
        let min = roots.protect(reduction_fold(
            heap,
            interner,
            MIN,
            combined,
            na_rm,
            caller_env,
            ReductionCall::OtherRange,
        )?);
        let max = reduction_fold(
            heap,
            interner,
            MAX,
            combined,
            na_rm,
            caller_env,
            ReductionCall::OtherRange,
        )?;
        let (Some(RObject::String(lo)), Some(RObject::String(hi))) =
            (heap.object(min), heap.object(max))
        else {
            return Err(EvalError::TypeError("invalid character range").into());
        };
        return Ok(heap.alloc(RObject::String(vec![lo[0], hi[0]])));
    }
    let combined = concat_vectors(heap, &inputs).map_err(RSignal::from)?;
    if let Some(RObject::Integer(values)) | Some(RObject::Logical(values)) = heap.object(combined) {
        let mut values = values.clone();
        if values.contains(&r_core::object::NA_INTEGER) {
            if !na_rm {
                let result = heap.alloc(RObject::Integer(vec![
                    r_core::object::NA_INTEGER,
                    r_core::object::NA_INTEGER,
                ]));
                return preserve_range_attributes(heap, interner, result, source);
            }
            values.retain(|v| *v != r_core::object::NA_INTEGER);
        }
        if values.is_empty() {
            let origin = if inputs
                .iter()
                .all(|&v| matches!(heap.object(v), Some(RObject::Logical(_))))
            {
                ReductionCall::OtherRange
            } else {
                ReductionCall::NumericRange
            };
            let result = empty_range(heap, interner, caller_env, origin)?;
            return preserve_range_attributes(heap, interner, result, source);
        }
        let lo = values.iter().copied().fold(i32::MAX, i32::min);
        let hi = values.iter().copied().fold(i32::MIN, i32::max);
        let result = heap.alloc(RObject::Integer(vec![lo, hi]));
        return preserve_range_attributes(heap, interner, result, source);
    }
    let mut values = reals_of_value(heap, combined).map_err(RSignal::from)?;
    if finite {
        values.retain(|v| v.is_finite());
    } else if values.iter().any(|v| v.is_nan()) {
        if !na_rm {
            let missing = if values.iter().copied().any(r_core::object::is_na_real) {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                f64::NAN
            };
            let result = heap.alloc(RObject::Real(vec![missing, missing]));
            return preserve_range_attributes(heap, interner, result, source);
        }
        values.retain(|v| !v.is_nan());
    }
    if values.is_empty() {
        let result = empty_range(heap, interner, caller_env, ReductionCall::NumericRange)?;
        return preserve_range_attributes(heap, interner, result, source);
    }
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let result = heap.alloc(RObject::Real(vec![lo, hi]));
    preserve_range_attributes(heap, interner, result, source)
}

/// Copy GNU's `mostattributes(mmm) <- attributes(elts[[1L]])` onto a pmin/pmax
/// result: preserves `dim` (and `dimnames`) when the product matches `len`,
/// `names` when its length matches `len`, and other non-structural attributes.
fn copy_pminmax_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    source: ValueId,
    len: usize,
) -> Result<ValueId, RSignal> {
    let mut out = result;
    let mut dim_ok = false;
    if let Some(dim) = get_attrib(heap, interner, source, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim)
    {
        let prod: i64 = dims.iter().map(|d| *d as i64).product();
        if prod == len as i64 {
            out = copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)?;
            dim_ok = true;
            if let Some(dn) = get_attrib(heap, interner, source, "dimnames") {
                out =
                    copy_with_attrib(heap, interner, out, "dimnames", dn).map_err(RSignal::from)?;
            }
        }
    }
    if !dim_ok
        && let Some(names) = get_attrib(heap, interner, source, "names")
        && vector_length(heap, names) == Some(len)
    {
        out = copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)?;
    }
    Ok(out)
}

/// pmin/pmax — elementwise extrema across the input vectors with recycling.
/// NA poisons a position unless na.rm strips it; integer inputs stay integer.
pub fn pminmax_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (inputs, na_rm, _) = collect_variadic_inputs(heap, interner, args, caller_env)?;
    if inputs.is_empty() {
        return Err(EvalError::TypeError("pmin/pmax require input").into());
    }
    // GNU do_pmin validates each atomic input until encountering
    // mixed empty/nonempty lengths. Later columns are then ignored.
    let empty = vector_length(heap, inputs[0]).unwrap_or(0) == 0;
    for &input in &inputs {
        if matches!(
            heap.object(input),
            Some(RObject::Complex(_) | RObject::Raw(_))
        ) {
            return Err(EvalError::TypeError("invalid input type").into());
        }
        if (vector_length(heap, input).unwrap_or(0) == 0) != empty {
            break;
        }
    }
    let want_min = op == PMIN;
    // GNU's character lattice exactly: any character input lifts every
    // operand to character — numbers rendering through as.character —
    // and the extrema compare lexicographically byte-wise.
    let any_character = inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::String(_))));
    if any_character {
        let columns: Vec<Vec<Option<String>>> = inputs
            .iter()
            .map(|v| {
                let n = vector_length(heap, *v).unwrap_or(0);
                match heap.object(*v).cloned() {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|s| {
                            let text = interner.string_text(*s).to_string();
                            // NA strings ride the interner's NA sentinel —
                            // the raw text never answers NA exactly as
                            // the character vector's own NA discipline.
                            if text == "\0NA" { None } else { Some(text) }
                        })
                        .collect(),
                    _ => {
                        let rs = reals_of_value(heap, *v).unwrap_or_default();
                        (0..n)
                            .map(|i| {
                                let x = rs.get(i).copied().unwrap_or(f64::NAN);
                                if x.is_nan() {
                                    None
                                } else if x.fract() == 0.0 && x.abs() < 1e15 {
                                    Some(format!("{}", x as i64))
                                } else {
                                    Some(format!("{x}"))
                                }
                            })
                            .collect()
                    }
                }
            })
            .collect();
        let len = columns.iter().map(|c| c.len()).max().unwrap_or(0);
        if len == 0 || columns.iter().any(|c| c.is_empty()) {
            return Ok(heap.alloc(RObject::String(Vec::new())));
        }
        let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(len);
        for i in 0..len {
            let mut acc: Option<String> = None;
            let mut saw_na = false;
            for col in &columns {
                let v = col[i % col.len().max(1)].clone();
                match v {
                    None => {
                        if !na_rm {
                            saw_na = true;
                            break;
                        }
                        continue;
                    }
                    Some(text) => {
                        acc = Some(match acc {
                            None => text,
                            Some(cur) => {
                                let better = if want_min { text < cur } else { text > cur };
                                if better { text } else { cur }
                            }
                        });
                    }
                }
            }
            if saw_na || acc.is_none() {
                out.push(interner.intern_string("\0NA"));
            } else if let Some(text) = acc {
                out.push(interner.intern_string(&text));
            }
        }
        let res = heap.alloc(RObject::String(out));
        return copy_pminmax_attributes(heap, interner, res, inputs[0], len);
    }
    let all_int = inputs.iter().all(|v| {
        matches!(
            heap.object(*v),
            Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        )
    });
    let columns: Vec<Vec<f64>> = inputs.iter().map(|v| numeric_vector(heap, *v)).collect();
    let int_columns: Vec<Vec<i32>> = if all_int {
        inputs
            .iter()
            .map(|v| match heap.object(*v) {
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.clone(),
                _ => Vec::new(),
            })
            .collect()
    } else {
        Vec::new()
    };
    // GNU's empty-input lattice exactly — any zero-length column yields the
    // empty result rather than recycling the others.
    let len = columns.iter().map(|c| c.len()).max().unwrap_or(0);
    if len == 0 || columns.iter().any(|c| c.is_empty()) {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if all_int {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let mut acc: Option<i32> = None;
            let mut saw_na = false;
            for col in &int_columns {
                let v = col[i % col.len().max(1)];
                if v == r_core::object::NA_INTEGER {
                    if !na_rm {
                        saw_na = true;
                        break;
                    }
                    continue;
                }
                acc = Some(match acc {
                    None => v,
                    Some(a) if want_min => a.min(v),
                    Some(a) => a.max(v),
                });
            }
            out.push(if saw_na {
                r_core::object::NA_INTEGER
            } else {
                acc.unwrap_or(r_core::object::NA_INTEGER)
            });
        }
        let res = heap.alloc(RObject::Integer(out));
        return copy_pminmax_attributes(heap, interner, res, inputs[0], len);
    }
    // Preserve the first value on ties (including signed zero).
    // With na.rm the next input replaces a missing accumulator, even
    // when also missing. Otherwise the last NA or NaN wins.
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let mut acc = columns[0][i % columns[0].len()];
        for col in &columns[1..] {
            let v = col[i % col.len()];
            let better = if want_min { v < acc } else { v > acc };
            if better || (na_rm && acc.is_nan()) || (!na_rm && v.is_nan()) {
                acc = v;
            }
        }
        out.push(acc);
    }
    let res = heap.alloc(RObject::Real(out));
    copy_pminmax_attributes(heap, interner, res, inputs[0], len)
}

// On a coordinate axis the zero factor in the complex trigonometric
// identities is exact, even when the other factor overflows or is undefined.
// Avoid Inf * 0 and NaN * 0 without losing the sign of a directed zero.
fn trig_product(x: f64, y: f64) -> f64 {
    if x == 0.0 && !y.is_finite() {
        return if y.is_nan() { x } else { x * y.signum() };
    }
    if y == 0.0 && !x.is_finite() {
        return if x.is_nan() { y } else { y * x.signum() };
    }
    x * y
}

/// sin/cos/tan and the log10/log2/gamma family — GNU's do_math1 and
/// do_log1arg arrangement exactly: the Math group dispatches first, the
/// elementwise computation answering over real-coerced or complex inputs,
/// the input's entire attribute chain riding the result exactly as
/// SHALLOW_DUPLICATE_ATTRIB arranges.
pub fn trig_unary(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::{NA_REAL_BITS, RComplex};
    let argc = raw_args(heap, args).len();
    if argc != 1 {
        let name = match op {
            LOG10 => "log10",
            LOG2 => "log2",
            SIN => "sin",
            COS => "cos",
            TAN => "tan",
            ASIN => "asin",
            ACOS => "acos",
            ATAN => "atan",
            SINH => "sinh",
            COSH => "cosh",
            TANH_F => "tanh",
            ASINH => "asinh",
            ACOSH => "acosh",
            ATANH => "atanh",
            COSPI => "cospi",
            SINPI => "sinpi",
            TANPI => "tanpi",
            GAMMAFN => "gamma",
            LGAMMAFN => "lgamma",
            DIGAMMA => "digamma",
            TRIGAMMA => "trigamma",
            FACTORIAL => "factorial",
            LFACTORIAL => "lfactorial",
            _ => "math",
        };
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to '{name}' which requires 1",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        if !matches!(
            op,
            LOG10 | LOG2 | SIN | COS | SINH | COSH | ASIN | ACOS | ATAN | TAN | TANH_F
        ) {
            return Err(EvalError::TypeError("unimplemented complex function").into());
        }
        let log_base = matches!(op, LOG10 | LOG2);
        // do_log1arg routes complex arguments through complex_math2, whose
        // empty result has no attributes, even when the input is named.
        if log_base && vals.is_empty() {
            return Ok(heap.alloc(RObject::Complex(Vec::new())));
        }
        let na = f64::from_bits(NA_REAL_BITS);
        let mut produced_nan = false;
        let out: Vec<RComplex> = vals
            .iter()
            .map(|z| {
                // z_logbase is a binary operation in GNU R. Unlike
                // cmath1 it lets clog observe the individual components.
                // Infinity dominates NaN in the modulus. Otherwise carry
                // the first NaN payload, including R's distinguished NA.
                if log_base && (z.r.is_nan() || z.i.is_nan()) {
                    if z.r.is_infinite() || z.i.is_infinite() {
                        return RComplex {
                            r: f64::INFINITY,
                            i: f64::NAN,
                        };
                    }
                    let part = if z.r.is_nan() { z.r } else { z.i };
                    return RComplex { r: part, i: part };
                }
                if complex_na(*z) {
                    return RComplex { r: na, i: na };
                }
                let (a, b) = (z.r, z.i);
                let value = match op {
                    // GNU z_logbase divides the principal logarithms as
                    // complex numbers, including the imaginary NaN at zero.
                    LOG10 | LOG2 => {
                        let base = if op == LOG10 {
                            std::f64::consts::LN_10
                        } else {
                            std::f64::consts::LN_2
                        };
                        complex_ops::divide(
                            RComplex {
                                r: complex_ops::log_abs(*z),
                                i: b.atan2(a),
                            },
                            RComplex { r: base, i: 0.0 },
                        )
                    }
                    ASIN => complex_zasin(*z),
                    ACOS => complex_zacos(*z),
                    ATAN => complex_zatan(*z),
                    SIN => RComplex {
                        r: trig_product(a.sin(), b.cosh()),
                        i: trig_product(a.cos(), b.sinh()),
                    },
                    COS => RComplex {
                        r: trig_product(a.cos(), b.cosh()),
                        i: trig_product(-a.sin(), b.sinh()),
                    },
                    SINH => RComplex {
                        r: trig_product(a.sinh(), b.cos()),
                        i: trig_product(a.cosh(), b.sin()),
                    },
                    COSH => RComplex {
                        r: trig_product(a.cosh(), b.cos()),
                        i: trig_product(a.sinh(), b.sin()),
                    },
                    TAN | TANH_F => {
                        // tan(z) = -i * tanh(i * z).
                        let (a, b) = if op == TAN { (-b, a) } else { (a, b) };
                        // tanh = sinh/cosh stabilized through the tanh(a)
                        // composition — dividing numerator and denominator
                        // by cosh(a) keeps large-real inputs finite exactly
                        // as libm's saturated complex tanh.
                        let ta = a.tanh();
                        let num = RComplex {
                            r: ta * b.cos(),
                            i: b.sin(),
                        };
                        let den = RComplex {
                            r: b.cos(),
                            i: ta * b.sin(),
                        };
                        let denom = den.r * den.r + den.i * den.i;
                        if denom == 0.0 {
                            RComplex {
                                r: f64::NAN,
                                i: f64::NAN,
                            }
                        } else {
                            let re = (num.r * den.r + num.i * den.i) / denom;
                            let im = (num.i * den.r - num.r * den.i) / denom;
                            if op == TAN {
                                RComplex { r: im, i: -re }
                            } else {
                                RComplex { r: re, i: im }
                            }
                        }
                    }
                    _ => unreachable!("unexpected primitive in trig_unary"),
                };
                // complex.c:cmath1 warns once only for a newly produced NaN.
                produced_nan |=
                    (value.r.is_nan() || value.i.is_nan()) && !a.is_nan() && !b.is_nan();
                value
            })
            .collect();
        if produced_nan && !heap.conditions.warn_suppressed {
            let name = match op {
                LOG10 => Some("log10"),
                LOG2 => Some("log2"),
                SIN => Some("sin"),
                COS => Some("cos"),
                SINH => Some("sinh"),
                COSH => Some("cosh"),
                _ => None,
            };
            if let Some(name) = name {
                r_math::error::warn_message_to(
                    &format!("NaNs produced in function \"{name}\""),
                    &mut heap.math.warnings,
                );
            }
        }
        let result = heap.alloc(RObject::Complex(out));
        // GNU's complex_math1 epilogue exactly — the input's attribute
        // chain riding the complex result exactly as the real path.
        return Ok(shallow_duplicate_attrib(heap, result, operands[0]));
    }
    let values = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let out: Vec<f64> = values
        .iter()
        .map(|v| {
            if v.is_nan() {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                match op {
                    SIN => v.sin(),
                    COS => v.cos(),
                    SINH => v.sinh(),
                    COSH => v.cosh(),
                    TANH_F => v.tanh(),
                    LOG10 => v.log10(),
                    LOG2 => v.log2(),
                    TAN => v.tan(),
                    ASIN => v.asin(),
                    ACOS => v.acos(),
                    ATAN => v.atan(),
                    GAMMAFN => {
                        r_math::special::gamma::gammafn_with_warnings(*v, &mut heap.math.warnings)
                    }
                    LGAMMAFN => {
                        r_math::special::gamma::lgammafn_with_warnings(*v, &mut heap.math.warnings)
                    }
                    DIGAMMA => r_math::special::polygamma::digamma(*v),
                    TRIGAMMA => r_math::special::polygamma::trigamma(*v),
                    // factorial and lfactorial are gamma(x+1) exactly as
                    // GNU's math1.c.
                    FACTORIAL => r_math::special::gamma::gammafn_with_warnings(
                        *v + 1.0,
                        &mut heap.math.warnings,
                    ),
                    LFACTORIAL => r_math::special::gamma::lgammafn_with_warnings(
                        *v + 1.0,
                        &mut heap.math.warnings,
                    ),
                    _ => v.tanh(),
                }
            }
        })
        .collect();
    // GNU's domain warning exactly as math_unary arranges — a NaN
    // produced from non-NaN input raising the deferred "NaNs produced"
    // with the primitive call reconstructed from raw argument syntax.
    let na_bits = r_core::object::NA_REAL_BITS;
    let produced = values.iter().enumerate().any(|(i, v)| {
        !v.is_nan()
            && out
                .get(i)
                .map(|o| o.is_nan() && o.to_bits() != na_bits)
                .unwrap_or(false)
    });
    if produced {
        let fname = match op {
            GAMMAFN => "gamma",
            LGAMMAFN => "lgamma",
            DIGAMMA => "digamma",
            TRIGAMMA => "trigamma",
            FACTORIAL => "factorial",
            LFACTORIAL => "lfactorial",
            SIN => "sin",
            COS => "cos",
            TAN => "tan",
            ASIN => "asin",
            ACOS => "acos",
            ATAN => "atan",
            SINH => "sinh",
            COSH => "cosh",
            _ => "tanh",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    let result = heap.alloc(RObject::Real(out));
    Ok(shallow_duplicate_attrib(heap, result, operands[0]))
}

/// atan2/beta/lbeta/choose/lchoose — GNU's two-argument elementwise
/// math exactly: both operands recycle in lockstep, NA propagates,
/// and the nmath kernels carry GNU's domain semantics.
pub fn math2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut operands: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let value = materialize_operand(heap, value)?;
        operands.push(value);
        cursor = next;
    }
    if operands.len() != 2 {
        return Err(RSignal::Error(EvalError::Condition(format!(
            "{} argument(s) supplied but 2 needed",
            operands.len()
        ))));
    }
    // GNU's z_atan2 exactly: complex operands evaluate catan(y/x) with
    // the quadrant correction — zero denominators answer the signed
    // half-plane exactly as the C99 composition arranges.
    if op == ATAN2 {
        let cx = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
        let cy = matches!(heap.object(operands[1]), Some(RObject::Complex(_)));
        if cx || cy {
            use r_core::object::RComplex;
            let xs = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
            let ys = as_complex_vec(heap, interner, operands[1]).map_err(RSignal::from)?;
            if xs.is_empty() || ys.is_empty() {
                return Ok(heap.alloc(RObject::Complex(Vec::new())));
            }
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            let cdiv = |x: RComplex, y: RComplex| {
                let d = y.r * y.r + y.i * y.i;
                RComplex {
                    r: (x.r * y.r + x.i * y.i) / d,
                    i: (x.i * y.r - x.r * y.i) / d,
                }
            };
            // C99's branch-exact catan exactly as the Hull decomposition
            // arranges — the real part answers through the signed
            // four-quadrant atan2 so the imaginary-axis singularities
            // resolve to the signed quarter-plane exactly as the platform
            // libm arranges, and the imaginary part carries the logarithm
            // ratio without the composition's catastrophic cancellation.
            let catan = |z: RComplex| -> RComplex {
                let x2 = z.r * z.r;
                let y2 = z.i * z.i;
                let num = x2 + (z.i + 1.0) * (z.i + 1.0);
                let den = x2 + (z.i - 1.0) * (z.i - 1.0);
                // The exact imaginary-axis singularities resolve the
                // real part to the signed quarter plane exactly as the
                // platform libm's branch discipline arranges — the
                // naive four-quadrant form would answer zero there.
                let real = if num == 0.0 || den == 0.0 {
                    (std::f64::consts::FRAC_PI_4).copysign(z.r)
                } else {
                    0.5 * (2.0 * z.r).atan2(1.0 - x2 - y2)
                };
                let imag = 0.25 * (num / den).ln();
                RComplex { r: real, i: imag }
            };
            let n = xs.len().max(ys.len());
            let na_bits = r_core::object::NA_REAL_BITS;
            let mut naflag = false;
            let out: Vec<RComplex> = (0..n)
                .map(|i| {
                    let yv = xs[i % xs.len()];
                    let xv = ys[i % ys.len()];
                    // GNU's complex_math2 missingness exactly: only when
                    // every part of both operands carries the NA bits does
                    // the element answer NA directly — anything less flows
                    // through the computation exactly as GNU arranges.
                    if yv.r.to_bits() == na_bits
                        && yv.i.to_bits() == na_bits
                        && xv.r.to_bits() == na_bits
                        && xv.i.to_bits() == na_bits
                    {
                        return RComplex { r: na, i: na };
                    }
                    let input_nan =
                        yv.r.is_nan() || yv.i.is_nan() || xv.r.is_nan() || xv.i.is_nan();
                    let result = if xv.r == 0.0 && xv.i == 0.0 {
                        if yv.r == 0.0 && yv.i == 0.0 {
                            RComplex { r: na, i: na }
                        } else {
                            let y = yv.r;
                            let dr = if y.is_nan() {
                                y
                            } else if y >= 0.0 {
                                std::f64::consts::FRAC_PI_2
                            } else {
                                -std::f64::consts::FRAC_PI_2
                            };
                            RComplex { r: dr, i: 0.0 }
                        }
                    } else {
                        let mut dr = catan(cdiv(yv, xv));
                        if xv.r < 0.0 {
                            dr.r += std::f64::consts::PI;
                        }
                        if dr.r > std::f64::consts::PI {
                            dr.r -= 2.0 * std::f64::consts::PI;
                        }
                        dr
                    };
                    // GNU's naflag exactly: a NaN part surfacing from
                    // NaN-free inputs raises the produced-NaNs warning.
                    if (result.r.is_nan() || result.i.is_nan()) && !input_nan {
                        naflag = true;
                    }
                    result
                })
                .collect();
            if naflag && !heap.conditions.warn_suppressed {
                r_math::error::warn_message_to(
                    "NaNs produced in function \"atan2\"",
                    &mut heap.math.warnings,
                );
            }
            // GNU's complex_math2 attribute arrangement exactly — the
            // recycled output length selecting the operand chain it
            // matches, ties favoring the first operand.
            let result = heap.alloc(RObject::Complex(out));
            return Ok(math2_attrib(
                heap,
                result,
                operands[0],
                operands[1],
                n,
                xs.len(),
                ys.len(),
            ));
        }
    }
    // GNU's isNumeric gate exactly — logical, integer, and real operands
    // reach the elementwise kernel, factor-classed integers excluded
    // exactly as the inherits check arranges; every other type raises
    // the mathematical-function error verbatim.
    let numericish = |v: ValueId| {
        matches!(
            heap.object(v),
            Some(RObject::Logical(_)) | Some(RObject::Real(_))
        ) || (matches!(heap.object(v), Some(RObject::Integer(_))) && !is_factor(heap, interner, v))
    };
    if !numericish(operands[0]) || !numericish(operands[1]) {
        return Err(EvalError::Condition(
            "non-numeric argument to mathematical function".to_string(),
        )
        .into());
    }
    let xs = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let ys = reals_of_value(heap, operands[1]).map_err(RSignal::from)?;
    // GNU's SETUP_Math2 empty lattice exactly — either operand empty
    // answering the empty real vector, the first operand's attribute
    // chain riding only when the first operand itself is empty.
    if xs.is_empty() || ys.is_empty() {
        let result = heap.alloc(RObject::Real(Vec::new()));
        return Ok(if xs.is_empty() {
            shallow_duplicate_attrib(heap, result, operands[0])
        } else {
            result
        });
    }
    let na_bits = r_core::object::NA_REAL_BITS;
    let n = xs.len().max(ys.len());
    let mut produced_nan = false;
    let out: Vec<f64> = (0..n)
        .map(|i| {
            let x = xs[i % xs.len()];
            let y = ys[i % ys.len()];
            // GNU's if_NA_Math2_set exactly — the NA payload wins outright,
            // any other NaN input answering R_NaN before the kernel runs.
            if x.to_bits() == na_bits || y.to_bits() == na_bits {
                f64::from_bits(na_bits)
            } else if x.is_nan() || y.is_nan() {
                f64::NAN
            } else {
                let value = match op {
                    ATAN2 => x.atan2(y),
                    BETA => r_math::special::beta_util::beta_with_warnings(
                        x,
                        y,
                        &mut heap.math.warnings,
                    ),
                    LBETA => {
                        r_math::special::lbeta::lbeta_with_warnings(x, y, &mut heap.math.warnings)
                    }
                    CHOOSE => {
                        r_math::special::choose::choose_with_warnings(x, y, &mut heap.math.warnings)
                    }
                    LCHOOSE => r_math::special::choose::lchoose_with_warnings(
                        x,
                        y,
                        &mut heap.math.warnings,
                    ),
                    PSIGAMMA => r_math::special::polygamma::psigamma(x, y),
                    _ => f64::NAN,
                };
                if value.is_nan() {
                    produced_nan = true;
                }
                value
            }
        })
        .collect();
    // GNU's FINISH_Math2 arrangement exactly — NaN results produced by the
    // kernel warn once, then the recycled output length selects the operand
    // chain it matches, ties favoring the first.
    if produced_nan {
        let fname = match op {
            ATAN2 => "atan2",
            BETA => "beta",
            LBETA => "lbeta",
            CHOOSE => "choose",
            LCHOOSE => "lchoose",
            PSIGAMMA => "psigamma",
            _ => "math2",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    let result = heap.alloc(RObject::Real(out));
    Ok(math2_attrib(
        heap,
        result,
        operands[0],
        operands[1],
        n,
        xs.len(),
        ys.len(),
    ))
}

/// `complex(length.out, real, imaginary)` — zeros by default exactly as
/// GNU's constructor, real/imaginary parts recycling through the length.
pub(super) fn complex_ctor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let mut length_out = 0usize;
    let mut real_vals: Vec<f64> = Vec::new();
    let mut imag_vals: Vec<f64> = Vec::new();
    let mut modulus_vals: Vec<f64> = Vec::new();
    let mut argument_vals: Vec<f64> = Vec::new();
    let mut saw_real = false;
    let mut saw_imag = false;
    let mut saw_modulus = false;
    let mut saw_argument = false;
    let mut collected: Vec<(Option<String>, Vec<f64>)> = Vec::new();
    let mut coercion_failure = false;
    let mut cursor = args;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        // Character input coerces through as.double exactly as GNU's
        // closure — decimal text parsing to its value, unparseable text
        // missing.
        let reals = match heap.object(value) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| {
                    let text = interner.string_text(*v);
                    if text == "\0NA" {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        match parse_gnu_double(text) {
                            Some(parsed) => parsed,
                            // GNU's coercion lattice exactly — unparseable
                            // text missing exactly as the arrangement, the
                            // warning firing once per call downstream.
                            None => {
                                coercion_failure = true;
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            }
                        }
                    }
                })
                .collect(),
            _ => numeric_vector(heap, value),
        };
        // GNU's partial matching exactly: tags resolve as unique prefixes
        // of the formals — re/im/mod/arg all expand positionally.
        let resolved = match tag_name.as_deref() {
            Some(tag) => {
                let formals = ["length.out", "real", "imaginary", "modulus", "argument"];
                let exact = formals.iter().position(|f| *f == tag);
                let matches: Vec<&str> = formals
                    .iter()
                    .copied()
                    .filter(|f| f.starts_with(tag))
                    .collect();
                match exact {
                    Some(pos) => Some(formals[pos]),
                    None if matches.len() == 1 => Some(matches[0]),
                    _ => None,
                }
            }
            None => None,
        };
        let _ = resolved;
        collected.push((tag_name.clone(), reals));
        cursor = next;
    }
    // GNU's coercion warning lattice exactly — the warning firing during
    // coercion exactly as the arrangement arranges, surviving downstream
    // error returns through the deferred buffer exactly as GNU arranges.
    if coercion_failure {
        let attribution = Some(
            internal_transparent_call_text(heap, interner)
                .unwrap_or_else(|| reconstruct_call_text(heap, interner, "complex", args)),
        );
        heap.defer_warning(("NAs introduced by coercion".to_string(), attribution));
    }
    // GNU's argument matching exactly: exact-then-partial tagged
    // resolution consumes its formals first, untagged arguments then
    // filling the remaining formals in declaration order — complex(1, 1,
    // length.out = 2) reading the positionals as real and imaginary.
    let formals = ["length.out", "real", "imaginary", "modulus", "argument"];
    let mut consumed = [false; 5];
    let mut untagged: Vec<Vec<f64>> = Vec::new();
    let mut length_raw: Vec<f64> = Vec::new();
    let mut saw_length = false;
    let mut unused: Vec<String> = Vec::new();
    for (tag_name, reals) in &collected {
        if let Some(tag) = tag_name {
            let exact = formals.iter().position(|f| *f == tag);
            let matches: Vec<&str> = formals
                .iter()
                .copied()
                .filter(|f| f.starts_with(tag.as_str()))
                .collect();
            let resolved_pos = match exact {
                Some(pos) => Some(pos),
                None if matches.len() == 1 => formals.iter().position(|f| *f == matches[0]),
                _ => None,
            };
            if let Some(pos) = resolved_pos {
                consumed[pos] = true;
                match pos {
                    0 => {
                        length_out = reals.first().copied().unwrap_or(0.0) as usize;
                        length_raw = reals.clone();
                        saw_length = true;
                    }
                    1 => {
                        real_vals = reals.clone();
                        saw_real = true;
                    }
                    2 => {
                        imag_vals = reals.clone();
                        saw_imag = true;
                    }
                    3 => {
                        modulus_vals = reals.clone();
                        saw_modulus = true;
                    }
                    _ => {
                        argument_vals = reals.clone();
                        saw_argument = true;
                    }
                }
            } else {
                // GNU's closure matching exactly: a tag matching no
                // formal is an unused argument error carrying its
                // spelling and value.
                let val_text = reals
                    .first()
                    .map(|v| {
                        if v.fract() == 0.0 && v.is_finite() {
                            format!("{}", *v as i64)
                        } else {
                            format!("{}", v)
                        }
                    })
                    .unwrap_or_default();
                unused.push(format!("{} = {}", tag, val_text));
            }
        } else {
            untagged.push(reals.clone());
        }
    }
    for reals in untagged {
        let slot = consumed.iter().position(|c| !c);
        let Some(pos) = slot else {
            // Positional arguments beyond the formals are unused exactly
            // as GNU's closure matching arranges.
            let val_text = reals
                .first()
                .map(|v| {
                    if v.fract() == 0.0 && v.is_finite() {
                        format!("{}", *v as i64)
                    } else {
                        format!("{}", v)
                    }
                })
                .unwrap_or_default();
            unused.push(val_text);
            continue;
        };
        consumed[pos] = true;
        match pos {
            0 => {
                length_out = reals.first().copied().unwrap_or(0.0) as usize;
                length_raw = reals.clone();
                saw_length = true;
            }
            1 => {
                real_vals = reals;
                saw_real = true;
            }
            2 => {
                imag_vals = reals;
                saw_imag = true;
            }
            3 => {
                modulus_vals = reals;
                saw_modulus = true;
            }
            _ => {
                argument_vals = reals;
                saw_argument = true;
            }
        }
    }
    // GNU's validation exactly: unused arguments error before any
    // construction, the length validation splitting its message across
    // the Cartesian do_complex path and the polar closure path.
    if let Some(first) = unused.first() {
        return Err(EvalError::Condition(format!("unused argument ({first})")).into());
    }
    let length_invalid = saw_length
        && (length_raw.is_empty()
            || length_raw
                .first()
                .map(|v| v.is_nan() || *v < 0.0)
                .unwrap_or(false));
    if length_invalid && !saw_modulus && !saw_argument {
        return Err(EvalError::Condition("invalid length".to_string()).into());
    }
    if length_invalid && (saw_modulus || saw_argument) {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let _ = length_raw;
    let _ = saw_length;
    // GNU's constructor discipline exactly: polar construction whenever
    // modulus or argument appear, the Cartesian form otherwise.
    if saw_modulus || saw_argument {
        let n = length_out.max(argument_vals.len()).max(modulus_vals.len());
        heap.check_allocation(n, 16)?;
        let out: Vec<RComplex> = (0..n)
            .map(|i| {
                let m = if modulus_vals.is_empty() {
                    if saw_modulus {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        1.0
                    }
                } else {
                    modulus_vals[i % modulus_vals.len()]
                };
                let a = if argument_vals.is_empty() {
                    if saw_argument {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        0.0
                    }
                } else {
                    argument_vals[i % argument_vals.len()]
                };
                // modulus * exp(1i * argument) exactly as GNU's closure —
                // the unit exponential carries cosine and sine directly.
                // An NA operand propagates as the complex NA rather than
                // washing out to NaN through the arithmetic.
                if m.to_bits() == r_core::object::NA_REAL_BITS
                    || a.to_bits() == r_core::object::NA_REAL_BITS
                {
                    RComplex {
                        r: f64::from_bits(r_core::object::NA_REAL_BITS),
                        i: 0.0,
                    }
                } else {
                    RComplex {
                        r: m * a.cos(),
                        i: m * a.sin(),
                    }
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    let _ = (saw_real, saw_imag);
    length_out = length_out.max(real_vals.len()).max(imag_vals.len());
    heap.check_allocation(length_out, 16)?;
    let out: Vec<RComplex> = (0..length_out)
        .map(|i| RComplex {
            r: if real_vals.is_empty() {
                0.0
            } else {
                real_vals[i % real_vals.len()]
            },
            i: if imag_vals.is_empty() {
                0.0
            } else {
                imag_vals[i % imag_vals.len()]
            },
        })
        .collect();
    Ok(heap.alloc(RObject::Complex(out)))
}

/// `summary(x)` — the default methods exactly as GNU's summary.default
/// family: numeric yields the five-number summary plus mean as a classed
/// vector, logical yields mode and counts, character yields the length/
/// unique/nchar profile, and factor/ordered yields level counts exactly
/// as summary.factor. The classed object prints through the
/// summaryDefault table path.
pub fn summary_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // promiseArgs before dispatch exactly as GNU's UseMethod lattice: the
    // selected method re-matches every supplied argument, dots included,
    // rather than receiving only the already-forced object.
    let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if cells.is_empty() {
        let _ = eval_args(heap, interner, args, caller_env, 1)?;
        unreachable!();
    }
    let mut promised_cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(cells.len());
    for (car, tag) in cells {
        let cell = if car == ValueId::MISSING
            || matches!(heap.object(car), Some(RObject::Promise { .. }))
        {
            car
        } else {
            r_core::eval::new_promise(heap, car, caller_env)
        };
        promised_cells.push((cell, tag));
    }
    let mut promised_args = ValueId::NIL;
    for (car, tag) in promised_cells.iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: promised_args,
            tag: *tag,
        });
    }
    let first_cell = promised_cells[0].0;
    if first_cell == ValueId::MISSING {
        return Err(EvalError::Condition("argument 1 is empty".to_string()).into());
    }
    let value = force_if_promise(heap, interner, first_cell)?;

    // GNU's UseMethod arrangement exactly — classed objects dispatch to
    // summary.<class> before any type-based computation. Primitive summary
    // has no closure activation whose home environment supplies the base
    // registered-methods table, so after the user-visible chain this probe
    // consults that table explicitly; this is where baked registrations
    // such as stats' summary.infl live.
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let base_table = heap
        .packages
        .base_env_id
        .and_then(|base| r_core::env::lookup_in_frame(heap, base, table_sym))
        .map(|binding| binding.value);
    let classes = class_vector(heap, interner, value);
    for (idx, class) in classes.iter().enumerate() {
        let method_sym = interner.intern_symbol(&format!("summary.{class}"));
        let mut found =
            dispatch::lookup_method_function_in_chain(heap, interner, caller_env, method_sym)?;
        if found.is_none()
            && let Some(genv) = heap.packages.global_env_id
            && genv != caller_env
        {
            found = dispatch::lookup_method_function_in_chain(heap, interner, genv, method_sym)?;
        }
        if found.is_none()
            && let Some(table) = base_table
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, method_sym)
        {
            let candidate = force_if_promise(heap, interner, binding.value)?;
            if matches!(
                heap.object(candidate),
                Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
            ) {
                found = Some(candidate);
            }
        }
        if let Some(method) = found {
            let method = force_if_promise(heap, interner, method)?;
            let remaining = classes[idx + 1..].to_vec();
            heap.eval
                .s3_dispatch
                .push(("summary".to_string(), value, remaining));
            let result = dispatch::s3_apply_args(heap, interner, method, promised_args, caller_env);
            heap.eval.s3_dispatch.pop();
            return result;
        }
    }

    // GNU's summary is UseMethod("summary"): with no class method the
    // R-level summary.default answers, so its quantile/mean lattice (Inf
    // handling, digits, logical/character/matrix forwarding) is the one
    // GNU ships rather than a parallel native computation.
    let default_sym = interner.intern_symbol("summary.default");
    if let Some((method, _)) = dispatch::resolve_s3_method(heap, interner, caller_env, default_sym)?
    {
        heap.eval
            .s3_dispatch
            .push(("summary".to_string(), value, Vec::new()));
        let result = dispatch::s3_apply_args(heap, interner, method, promised_args, caller_env);
        heap.eval.s3_dispatch.pop();
        return result;
    }

    // Non-dispatching summary computations are ordinary visible primitive
    // results; only a selected method may make the answer invisible.
    heap.eval.visible = true;

    // GNU's summary.default forwarding exactly — a matrix reaching the
    // default computation hands off to summary.matrix through the
    // closure exactly as the base lattice arranges, the AsIs wrapper
    // riding along precisely because no summary.AsIs exists.
    let is_matrix = get_attrib(heap, interner, value, "dim").is_some_and(
        |dim_id| matches!(heap.object(dim_id), Some(RObject::Integer(dims)) if dims.len() == 2),
    );
    if is_matrix {
        let method_sym = interner.intern_symbol("summary.matrix");
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let applied = r_core::eval::apply_closure_public(
                    heap,
                    interner,
                    formals,
                    body,
                    env,
                    promised_args,
                    caller_env,
                )?;
                return force_if_promise(heap, interner, applied);
            }
        }
    }

    let names_attr = |heap: &mut Heap,
                      interner: &mut SymbolInterner,
                      target: ValueId,
                      names: &[&str]|
     -> Result<ValueId, RSignal> {
        let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(interned));
        copy_with_attrib(heap, interner, target, "names", names_obj).map_err(Into::into)
    };
    let class_summary = |heap: &mut Heap,
                         interner: &mut SymbolInterner,
                         target: ValueId|
     -> Result<ValueId, RSignal> {
        // GNU's exact class vector — summaryDefault first, table riding
        // the second position exactly as summary.default arranges.
        let class_obj = heap.alloc(RObject::String(vec![
            interner.intern_string("summaryDefault"),
            interner.intern_string("table"),
        ]));
        copy_with_attrib(heap, interner, target, "class", class_obj).map_err(Into::into)
    };

    // factor/ordered: level counts exactly as summary.factor — a plain
    // named integer vector, NAs count appended when missing values exist.
    if is_factor(heap, interner, value) {
        let levels = get_attrib(heap, interner, value, "levels")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        let codes: Vec<i32> = match heap.object(value) {
            Some(RObject::Integer(vals)) => vals.clone(),
            _ => Vec::new(),
        };
        let mut counts = vec![0i32; levels.len()];
        let mut na_count = 0i32;
        for code in &codes {
            if *code == r_core::object::NA_INTEGER {
                na_count += 1;
            } else if *code >= 1 && (*code as usize) <= levels.len() {
                counts[(*code - 1) as usize] += 1;
            }
        }
        let mut names: Vec<&str> = levels.iter().map(|s| s.as_str()).collect();
        if na_count > 0 {
            counts.push(na_count);
            names.push("NAs");
        }
        let result = heap.alloc(RObject::Integer(counts));
        return names_attr(heap, interner, result, &names);
    }

    match heap.object(value) {
        Some(RObject::Real(_)) | Some(RObject::Integer(_)) => {
            let vals: Vec<f64> = match heap.object(value) {
                Some(RObject::Real(v)) => v.clone(),
                Some(RObject::Integer(v)) => v
                    .iter()
                    .map(|&x| {
                        if x == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            x as f64
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let mut finite: Vec<f64> = vals.iter().copied().filter(|v| !v.is_nan()).collect();
            let na_count = vals.len() - finite.len();
            finite.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            // GNU's quantile type 7 interpolation exactly as the default.
            let quantile7 = |sorted: &[f64], prob: f64| -> f64 {
                let n = sorted.len();
                if n == 0 {
                    return f64::from_bits(r_core::object::NA_REAL_BITS);
                }
                if n == 1 {
                    return sorted[0];
                }
                let h = 1.0 + (n as f64 - 1.0) * prob;
                let lower = h.floor() as usize;
                if lower >= n {
                    return sorted[n - 1];
                }
                let frac = h - lower as f64;
                sorted[lower - 1] + frac * (sorted[lower] - sorted[lower - 1])
            };
            let (min, q1, median, mean, q3, max);
            if finite.is_empty() {
                let na = f64::from_bits(r_core::object::NA_REAL_BITS);
                min = na;
                q1 = na;
                median = na;
                mean = f64::NAN;
                q3 = na;
                max = na;
            } else {
                min = finite[0];
                q1 = quantile7(&finite, 0.25);
                median = quantile7(&finite, 0.5);
                mean = finite.iter().sum::<f64>() / finite.len() as f64;
                q3 = quantile7(&finite, 0.75);
                max = finite[finite.len() - 1];
            }
            let mut stats = vec![min, q1, median, mean, q3, max];
            let mut names = vec!["Min.", "1st Qu.", "Median", "Mean", "3rd Qu.", "Max."];
            if na_count > 0 {
                stats.push(na_count as f64);
                names.push("NAs");
            }
            let result = heap.alloc(RObject::Real(stats));
            let result = names_attr(heap, interner, result, &names)?;
            class_summary(heap, interner, result)
        }
        Some(RObject::Logical(vals)) => {
            let vals = vals.clone();
            let mut false_count = 0i32;
            let mut true_count = 0i32;
            let mut na_count = 0i32;
            for v in &vals {
                if *v == r_core::object::NA_INTEGER {
                    na_count += 1;
                } else if *v != 0 {
                    true_count += 1;
                } else {
                    false_count += 1;
                }
            }
            // GNU's logical summary is a character matrix of mode plus
            // counts, NAs column only when missing values exist.
            let mut cells = vec!["logical".to_string()];
            let mut names = vec!["Mode".to_string()];
            // GNU table(object, exclude = NULL) lattice exactly: a count
            // column appears only for values actually present in the
            // input — table never reports the zero-count unused level of
            // a logical vector.
            if false_count > 0 {
                names.push("FALSE".to_string());
                cells.push(false_count.to_string());
            }
            if true_count > 0 {
                names.push("TRUE".to_string());
                cells.push(true_count.to_string());
            }
            if na_count > 0 {
                names.push("NAs".to_string());
                cells.push(na_count.to_string());
            }
            let interned: Vec<_> = cells.iter().map(|c| interner.intern_string(c)).collect();
            let result = heap.alloc(RObject::String(interned));
            let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            let result = names_attr(heap, interner, result, &name_refs)?;
            class_summary(heap, interner, result)
        }
        Some(RObject::String(vals)) => {
            let texts: Vec<String> = vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect();
            let total = texts.len() as i32;
            let non_na: Vec<&String> = texts.iter().filter(|s| !s.starts_with('\0')).collect();
            let na_count = total as usize - non_na.len();
            let mut unique = std::collections::HashSet::new();
            let mut blank = 0i32;
            for s in &non_na {
                unique.insert(s.as_str());
                if s.is_empty() {
                    blank += 1;
                }
            }
            let min_nchar = if non_na.is_empty() {
                r_core::object::NA_INTEGER
            } else {
                non_na
                    .iter()
                    .map(|s| s.chars().count() as i32)
                    .min()
                    .unwrap_or(0)
            };
            let max_nchar = if non_na.is_empty() {
                r_core::object::NA_INTEGER
            } else {
                non_na
                    .iter()
                    .map(|s| s.chars().count() as i32)
                    .max()
                    .unwrap_or(0)
            };
            let mut stats = vec![total, unique.len() as i32, blank, min_nchar, max_nchar];
            let mut names = vec!["Length", "N.unique", "N.blank", "Min.nchar", "Max.nchar"];
            if na_count > 0 {
                stats.push(na_count as i32);
                names.push("NAs");
            }
            let result = heap.alloc(RObject::Integer(stats));
            let result = names_attr(heap, interner, result, &names)?;
            class_summary(heap, interner, result)
        }
        _ => Ok(value),
    }
}

/// Round at an integer decimal position using the same path as R's round().
pub fn round_half_even(v: f64, digits: i32) -> f64 {
    fround_gnu(v, f64::from(digits))
}

/// GNU's fprec exactly as nmath/fprec.c: digits rounding half-away to an
/// integer capped at 22 and floored at 1, infinite digits answering the
/// input unchanged or collapsing to one digit, NaN in either operand
/// propagating through the IEEE addition. The scaling splits at the
/// denormal boundary exactly as the max10e discipline arranges.
fn fprec(x: f64, digits: f64) -> f64 {
    const MAX_DIGITS: i32 = 22;
    const MAX10E: i32 = 308;
    if x.is_nan() || digits.is_nan() {
        // GNU relies on the hardware propagating the NaN payload through
        // the addition — x + digits of an NA operand answering NA. Rust's
        // arithmetic canonicalizes, so the payload propagates explicitly:
        // an NA in either operand answers NA, plain NaN otherwise.
        let na_bits = r_core::object::NA_REAL_BITS;
        if x.to_bits() == na_bits || digits.to_bits() == na_bits {
            return f64::from_bits(na_bits);
        }
        return x + digits;
    }
    if !x.is_finite() {
        return x;
    }
    let mut digits = digits;
    if !digits.is_finite() {
        if digits > 0.0 {
            return x;
        } else {
            digits = 1.0;
        }
    }
    if x == 0.0 {
        return x;
    }
    // C round() rounds half away from zero — digits 2.5 answering three
    // significant digits exactly as GNU.
    let mut dig = digits.round() as i32;
    if dig > MAX_DIGITS {
        return x;
    } else if dig < 1 {
        dig = 1;
    }
    let sgn = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let l10 = x.log10();
    let mut e10 = dig - 1 - l10.floor() as i32;
    if l10.abs() < (MAX10E - 2) as f64 {
        let mut p10 = 1.0;
        if e10 > MAX10E {
            p10 = pow_di(10.0, e10 - MAX10E);
            e10 = MAX10E;
        }
        if e10 > 0 {
            let pow10 = pow_di(10.0, e10);
            sgn * (((x * pow10) * p10).round_ties_even() / pow10) / p10
        } else {
            let pow10 = pow_di(10.0, -e10);
            sgn * ((x / pow10).round_ties_even() * pow10)
        }
    } else {
        // The large/small-magnitude path: scaled rounding through floor
        // with the half offset exactly as the full-precision discipline.
        let do_round = f64::MAX.log10() - l10 >= pow_di(10.0, -dig);
        let e2 = dig + if e10 > 0 { 1 } else { -1 } * MAX_DIGITS;
        let p10 = pow_di(10.0, e2);
        let p10_big = pow_di(10.0, e10 - e2);
        let mut xr = x * p10;
        xr *= p10_big;
        if do_round {
            xr += 0.5;
        }
        let xr = xr.floor() / p10;
        sgn * xr / p10_big
    }
}

/// Signif through the exact fprec port — the digits argument carrying
/// its f64 value so NA/NaN/Inf distinctions survive.
fn signif_digits(v: f64, digits: f64) -> f64 {
    fprec(v, digits)
}

/// GNU sinpi exactness: integer inputs are exactly zero, half-integers
/// exactly ±1 — computed by remainder reduction into (-1, 1], matching
/// GNU R's `src/nmath/cospi.c` so `sinpi(x + 2*k) == sinpi(x)` bit-for-bit.
pub fn sinpi_exact(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return f64::NAN;
    }
    let mut r = x % 2.0;
    if r <= -1.0 {
        r += 2.0;
    } else if r > 1.0 {
        r -= 2.0;
    }
    if r == 0.0 || r == 1.0 {
        return 0.0;
    }
    if r == 0.5 {
        return 1.0;
    }
    if r == -0.5 {
        return -1.0;
    }
    (r * std::f64::consts::PI).sin()
}

/// GNU cospi exactness: integer inputs alternate ±1, half-integers are
/// exactly zero, matching GNU R's `src/nmath/cospi.c`.
pub fn cospi_exact(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return f64::NAN;
    }
    let r = x.abs() % 2.0;
    if r % 1.0 == 0.5 {
        return 0.0;
    }
    if r == 1.0 {
        return -1.0;
    }
    if r == 0.0 {
        return 1.0;
    }
    (r * std::f64::consts::PI).cos()
}

/// GNU `Rtanpi` exactly: reduce modulo one period into (-1/2, 1/2],
/// answer NaN at the half-period singularity, and keep integral and
/// quarter-period inputs exact.
pub fn tanpi_exact(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() {
        return f64::NAN;
    }
    let mut r = x % 1.0;
    if r <= -0.5 {
        r += 1.0;
    } else if r > 0.5 {
        r -= 1.0;
    }
    if r == 0.0 {
        0.0
    } else if r == 0.5 {
        f64::NAN
    } else if r == 0.25 {
        1.0
    } else if r == -0.25 {
        -1.0
    } else {
        (r * std::f64::consts::PI).tan()
    }
}

/// lgamma(x + 1) — log-factorial exactly as GNU's multinomial needs.
pub fn lgamma1p(x: f64, warnings: &mut r_math::error::WarningSink) -> f64 {
    r_math::special::gamma::lgammafn1p_with_warnings(x, warnings)
}

pub(super) fn any_builtin(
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
        if super::vectors::storage_length(heap, input)? == 0 {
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
            _ => super::types::type_name(heap, input),
        };
        let direct = matches!(kind, "integer" | "logical");
        if !direct {
            super::conditions::signal_warning_with_call(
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

pub(super) fn which_min_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let roots = heap.eval.eval_roots.frame();
    let source = roots.protect(operands[0]);
    if source == ValueId::NIL {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    let input = match heap.object(source) {
        Some(RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_)) => source,
        _ => coercion::coerce_double(heap, interner, source, Some(caller_env))?,
    };
    let xs = numerics_of(heap, input)?;
    let mut best: Option<usize> = None;
    for (index, v) in xs.iter().enumerate() {
        if v.is_nan() {
            continue;
        }
        best = match best {
            None => Some(index),
            Some(b) => {
                let better = if id == WHICH_MIN {
                    *v < xs[b]
                } else {
                    *v > xs[b]
                };
                if better { Some(index) } else { Some(b) }
            }
        };
    }
    let Some(index) = best else {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    };
    let result = roots.protect(heap.alloc(RObject::Integer(vec![(index + 1) as i32])));
    if let Some(names) = get_attrib(heap, interner, source, "names")
        && let Some(RObject::String(values)) = heap.object(names)
        && let Some(&name) = values.get(index)
    {
        let names = heap.alloc(RObject::String(vec![name]));
        return Ok(copy_with_attrib(heap, interner, result, "names", names)?);
    }
    Ok(result)
}

pub(super) fn iqr_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // IQR(x) = diff(quantile(x, c(.25, .75))) with NA removal
    // exactly as GNU's default — type 7 interpolation.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let mut vals = numerics_of(heap, operands[0]).map_err(RSignal::from)?;
    vals.retain(|v| !v.is_nan());
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let quantile7 = |sorted: &[f64], prob: f64| -> f64 {
        let n = sorted.len();
        if n == 0 {
            return f64::NAN;
        }
        if n == 1 {
            return sorted[0];
        }
        let h = 1.0 + (n as f64 - 1.0) * prob;
        let lower = h.floor() as usize;
        if lower >= n {
            return sorted[n - 1];
        }
        let frac = h - lower as f64;
        sorted[lower - 1] + frac * (sorted[lower] - sorted[lower - 1])
    };
    let iqr = quantile7(&vals, 0.75) - quantile7(&vals, 0.25);
    Ok(heap.alloc(RObject::Real(vec![iqr])))
}

pub(super) fn round_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's rounding family: round is half-to-even at digit
    // position, signif counts significant digits — digits
    // defaulting 0 and 6 respectively exactly as GNU.
    //
    // GNU do_Math2's dispatch ordering exactly as arithmetic.c arranges:
    // the rounding family are Math group members whose method dispatch
    // precedes the strict two-formal matching, because methods are allowed
    // to carry extra formals the primitive signature does not — round.POSIXt's
    // units — so round first matches the lenient (x, ...) signature, which
    // absorbs every extra actual instead of erroring, and only the
    // non-dispatched fallback re-matches (x, digits) strictly. signif strict-
    // matches before dispatch exactly as do_Math2's is_signif branch arranges.
    //
    // evalListKeepMissing exactly: every argument evaluates exactly once in
    // supplied order before anything else runs — the oracle fires a side-
    // effecting extra argument even when the method application errors
    // afterwards — and every downstream lattice carries the resulting VALUES
    // exactly as GNU's value lattice arranges, so nothing can re-evaluate
    // whether or not a method answers.
    let mut supplied: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let val = if car == ValueId::MISSING {
            ValueId::MISSING
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let forced = force_if_promise(heap, interner, evaluated)?;
            materialize_operand(heap, forced)?
        };
        supplied.push((val, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if supplied.is_empty() {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    let tags: Vec<Option<String>> = supplied
        .iter()
        .map(|(_, tag)| match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        })
        .collect();
    let values: Vec<ValueId> = supplied.iter().map(|(value, _)| *value).collect();
    let default_digits = if id == ROUND { 0.0 } else { 6.0 };
    let slots: Vec<Option<ValueId>> = if id == ROUND {
        // match_round_gen_args exactly: the exact-x actual leads the lattice
        // — a second exact-x actual raising the multiple-match error before
        // dispatch exactly as the (x, ...) pre-match arranges — otherwise the
        // first untagged actual leads, the remainder following in supplied
        // order. The leading cell carries no tag exactly as the matchArgs
        // lattice arranges.
        let exact_x: Vec<usize> = (0..supplied.len())
            .filter(|&i| tags[i].as_deref() == Some("x"))
            .collect();
        if exact_x.len() > 1 {
            return Err(EvalError::TypeError(
                "formal argument \"x\" matched by multiple actual arguments",
            )
            .into());
        }
        let x_index: Option<usize> = exact_x
            .first()
            .copied()
            .or_else(|| (0..supplied.len()).find(|&i| tags[i].is_none()));
        let order: Vec<usize> = match x_index {
            Some(xi) if xi != 0 => {
                let mut arranged = vec![xi];
                arranged.extend((0..supplied.len()).filter(|&i| i != xi));
                arranged
            }
            _ => (0..supplied.len()).collect(),
        };
        if let Some(xi) = x_index
            && values[xi] != ValueId::MISSING
        {
            let mut spine = ValueId::NIL;
            for &i in order.iter().rev() {
                let tag = if Some(i) == x_index {
                    ValueId::NIL
                } else {
                    supplied[i].1
                };
                spine = heap.alloc(RObject::Pairlist {
                    car: values[i],
                    cdr: spine,
                    tag,
                });
            }
            let ordered_values: Vec<ValueId> = order.iter().map(|&i| values[i]).collect();
            // GNU's DispatchGroup exactly — round.POSIXt/round.Date answering
            // through the rearranged lattice before any strict matching runs,
            // the continuation key staying the primitive's entry lattice so
            // round.Date's NextMethod re-entry skips the classes already
            // walked exactly as the group lattice arranges.
            if let Some(value) = dispatch::group_method_keyed(
                heap,
                interner,
                "Math",
                id,
                spine,
                caller_env,
                &ordered_values,
                args,
            )? {
                return Ok(value);
            }
        }
        // The non-dispatched fallback re-matches strictly exactly as
        // do_Math2's !dispatched branch arranges — the unused-argument gate
        // firing only now that every method had the original lattice first.
        // Using match_raw_args preserves ValueId::MISSING slots instead of
        // evaluating MISSING into logical TRUE.
        let mut fallback_spine = ValueId::NIL;
        for &i in order.iter().rev() {
            let tag = if Some(i) == x_index {
                ValueId::NIL
            } else {
                supplied[i].1
            };
            fallback_spine = heap.alloc(RObject::Pairlist {
                car: values[i],
                cdr: fallback_spine,
                tag,
            });
        }
        r_core::prim::match_raw_args(heap, interner, fallback_spine, &["x", "digits"])?
    } else {
        // signif exactly as do_Math2's is_signif branch arranges: the strict
        // (x, digits) matching precedes dispatch, so extra actuals error
        // before the method scan exactly as the oracle arranges.
        let mut strict_spine = ValueId::NIL;
        for (value, tag) in supplied.iter().rev() {
            strict_spine = heap.alloc(RObject::Pairlist {
                car: *value,
                cdr: strict_spine,
                tag: *tag,
            });
        }
        let strict_slots =
            r_core::prim::match_raw_args(heap, interner, strict_spine, &["x", "digits"])?;
        if let Some(x_value) = strict_slots[0].filter(|&v| v != ValueId::MISSING) {
            // The dispatch lattice arranges in formal order exactly as the
            // matchArgs arrangement answers it — x then digits, digits
            // defaulting exactly as do_Math2's SETCADR arranges, both cells
            // untagged exactly as the matched lattice arranges.
            let digits_value = strict_slots[1]
                .filter(|&v| v != ValueId::MISSING)
                .unwrap_or_else(|| heap.alloc(RObject::Real(vec![default_digits])));
            let mut spine = heap.alloc(RObject::Pairlist {
                car: digits_value,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            spine = heap.alloc(RObject::Pairlist {
                car: x_value,
                cdr: spine,
                tag: ValueId::NIL,
            });
            let operands = [x_value, digits_value];
            if let Some(value) = dispatch::group_method_keyed(
                heap, interner, "Math", id, spine, caller_env, &operands, args,
            )? {
                return Ok(value);
            }
        }
        strict_slots
    };
    let slots: Vec<Option<ValueId>> = slots
        .into_iter()
        .map(|slot| slot.filter(|&v| v != ValueId::MISSING))
        .collect();
    if slots.first().is_none_or(|slot| slot.is_none()) {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    let operands: Vec<ValueId> = slots.into_iter().flatten().collect();
    // GNU's digits lattice exactly as do_Math2 arranges: absent, the
    // default answers; present but empty errors immediately; non-numeric
    // raises the mathematical-function message exactly as math2's gate.
    let default_digits = if id == ROUND { 0.0 } else { 6.0 };
    let digits_vec: Vec<f64> = if operands.len() > 1 {
        match reals_of_value(heap, operands[1]) {
            Ok(vals) => {
                if vals.is_empty() {
                    return Err(EvalError::TypeError("invalid second argument of length 0").into());
                }
                vals.clone()
            }
            Err(_) => {
                return Err(
                    EvalError::TypeError("non-numeric argument to mathematical function").into(),
                );
            }
        }
    } else {
        vec![default_digits]
    };
    let x_numeric = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    let x_complex = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
    if !x_numeric && !x_complex {
        return Err(EvalError::TypeError("non-numeric argument to mathematical function").into());
    }
    // GNU's complex rounding exactly as complex.c: round answers
    // z_rround — ties-even at the digit position per part, digits
    // recycling per element — while signif answers z_prec, both
    // parts scaling by the element's shared maximum magnitude
    // before the significant-digit rounding.
    // The absent-digits lattice reads as GNU's defaulted scalar — a
    // length-one constant carrying no attributes exactly as do_Math2's
    // SETCADR arranges.
    let sb = operands.get(1).copied().unwrap_or(ValueId::NIL);
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        let vals = vals.clone();
        // GNU's complex_math2 empty lattice exactly — either operand
        // empty answering the bare empty vector, no attribute chain
        // riding exactly as the early return arranges.
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::Complex(Vec::new())));
        }
        // GNU's complex_math2 recycling exactly — both operands recycling
        // in lockstep to the longer extent exactly as MOD_ITERATE2
        // arranges, no multiplicity warning exactly as math2.
        let out_len = vals.len().max(digits_vec.len());
        let out: Vec<r_core::object::RComplex> = (0..out_len)
            .map(|index| {
                let z = vals[index % vals.len()];
                let el_digits = digits_vec[index % digits_vec.len()];
                if z.r.is_nan() || z.i.is_nan() {
                    return r_core::object::RComplex { r: z.r, i: z.i };
                }
                if id == ROUND {
                    let part = |v: f64| {
                        if v.is_nan() || !v.is_finite() {
                            v
                        } else {
                            fround_gnu(v, el_digits)
                        }
                    };
                    r_core::object::RComplex {
                        r: part(z.r),
                        i: part(z.i),
                    }
                } else {
                    // z_prec exactly as complex.c: significance keys on the
                    // larger finite component magnitude, digit counts clamp to
                    // 1..22, and decimal positions beyond 306 pre-scale by
                    // 1e4 so fround's power-of-ten lattice cannot underflow.
                    let m1 = z.r.abs();
                    let m2 = z.i.abs();
                    let mut mag = 0.0;
                    if m1.is_finite() {
                        mag = m1;
                    }
                    if m2.is_finite() && m2 > mag {
                        mag = m2;
                    }
                    if mag == 0.0 {
                        return r_core::object::RComplex { r: z.r, i: z.i };
                    }
                    if !el_digits.is_finite() {
                        if el_digits > 0.0 {
                            return r_core::object::RComplex { r: z.r, i: z.i };
                        }
                        return r_core::object::RComplex { r: 0.0, i: 0.0 };
                    }
                    let mut dig = (el_digits + 0.5).floor() as i32;
                    if dig > 22 {
                        return r_core::object::RComplex { r: z.r, i: z.i };
                    }
                    if dig < 1 {
                        dig = 1;
                    }
                    let mag10 = mag.log10().floor() as i32;
                    dig = dig - mag10 - 1;
                    if dig > 306 {
                        let pow10 = 1.0e4;
                        let digits = (dig - 4) as f64;
                        r_core::object::RComplex {
                            r: fround_gnu(pow10 * z.r, digits) / pow10,
                            i: fround_gnu(pow10 * z.i, digits) / pow10,
                        }
                    } else {
                        let digits = dig as f64;
                        r_core::object::RComplex {
                            r: fround_gnu(z.r, digits),
                            i: fround_gnu(z.i, digits),
                        }
                    }
                }
            })
            .collect();
        let result = heap.alloc(RObject::Complex(out));
        return Ok(math2_attrib(
            heap,
            result,
            operands[0],
            sb,
            out_len,
            vals.len(),
            digits_vec.len(),
        ));
    }
    let values = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    // GNU's SETUP_Math2 empty arrangement exactly — the empty input
    // answering the empty vector with its own attribute chain.
    if values.is_empty() {
        let result = heap.alloc(RObject::Real(Vec::new()));
        return Ok(shallow_duplicate_attrib(heap, result, operands[0]));
    }
    // GNU's math2 recycling exactly — both operands recycling in lockstep
    // to the longer extent exactly as MOD_ITERATE2 arranges.
    let out_len = values.len().max(digits_vec.len());
    let out: Vec<f64> = (0..out_len)
        .map(|index| {
            let v = values[index % values.len()];
            let el_digits = digits_vec[index % digits_vec.len()];
            if id == ROUND {
                if v.is_nan() || !v.is_finite() {
                    v
                } else {
                    fround_gnu(v, el_digits)
                }
            } else {
                // fprec handles its own NaN/Inf discipline — the
                // digits operand's NA propagating through the IEEE
                // addition exactly as GNU.
                signif_digits(v, el_digits)
            }
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    Ok(math2_attrib(
        heap,
        result,
        operands[0],
        sb,
        out_len,
        values.len(),
        digits_vec.len(),
    ))
}

// A classed value falls back to its is.na method when anyNA dispatch does
// not establish missingness. GNU uses any(is.na(x)) for that fallback.
fn anyna_class_fallback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<bool, RSignal> {
    let operand = heap.alloc(RObject::Promise {
        expr: value,
        env: caller_env,
        value,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: operand,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    if let Some(flags) = try_method_dispatch(heap, interner, "is.na", args, caller_env)? {
        return Ok(
            matches!(heap.object(flags), Some(RObject::Logical(values)) if values.contains(&1)),
        );
    }
    Ok(crate::primitives::types::any_na_scan(
        heap, interner, value, false,
    ))
}

fn anyna_recursive_scan(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    caller_env: ValueId,
) -> Result<bool, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(x);
    let items = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        Some(RObject::Pairlist { .. }) => raw_args(heap, x),
        _ => {
            return Ok(crate::primitives::types::any_na_scan(
                heap, interner, x, true,
            ));
        }
    };
    for item in items {
        if get_attrib(heap, interner, item, "class").is_none() {
            if anyna_recursive_scan(heap, interner, item, caller_env)? {
                return Ok(true);
            }
            continue;
        }
        for class in class_vector(heap, interner, item) {
            let symbol = interner.intern_symbol(&format!("anyNA.{class}"));
            let Some((_, binding)) = r_core::env::lookup(heap, caller_env, symbol) else {
                continue;
            };
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let yes = heap.alloc(RObject::Logical(vec![1]));
                let tail = heap.alloc(RObject::Pairlist {
                    car: yes,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let operand = heap.alloc(RObject::Promise {
                    expr: item,
                    env: caller_env,
                    value: item,
                });
                let args = heap.alloc(RObject::Pairlist {
                    car: operand,
                    cdr: tail,
                    tag: ValueId::NIL,
                });
                let answer = r_core::eval::apply_closure_public(
                    heap, interner, formals, body, env, args, caller_env,
                )?;
                let answer = force_if_promise(heap, interner, answer)?;
                // GNU coerces only the first element here. TRUE and NA
                // both establish missingness in the recursive call.
                if crate::primitives::coercion::first_as_logical(heap, answer) != Some(0) {
                    return Ok(true);
                }
                break;
            }
        }
        if anyna_class_fallback(heap, interner, item, caller_env)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn anyna_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exact argument lattice — count validation before
    // matching, exact-then-partial-then-positional arrangement,
    // internal-generic dispatch for classed input, and the
    // elementwise scan exactly as the missing lattice arranges.
    let mut count = 0usize;
    let mut scan = args;
    while let Some(RObject::Pairlist { cdr, .. }) = heap.object(scan) {
        count += 1;
        if *cdr == ValueId::NIL {
            break;
        }
        scan = *cdr;
    }
    if count == 0 || count > 2 {
        return Err(EvalError::Condition("anyNA takes 1 or 2 arguments".to_string()).into());
    }
    // collect (tag-text, expr) exactly as the call arranges
    let mut parts: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        let tag_text = match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        parts.push((tag_text, *car));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
    }
    // GNU's exact-then-partial matching over the (x, recursive)
    // formals, positional fill last
    let formals = ["x", "recursive"];
    let mut slots: Vec<Option<usize>> = vec![None; 2];
    let mut used = vec![false; parts.len()];
    for pass in 0..2 {
        for (i, (tag, _)) in parts.iter().enumerate() {
            if used[i] {
                continue;
            }
            if let Some(name) = tag {
                let hit = formals.iter().position(|f| {
                    if pass == 0 {
                        f == &name.as_str()
                    } else {
                        name.len() < f.len() && f.starts_with(name.as_str())
                    }
                });
                if let Some(fi) = hit
                    && slots[fi].is_none()
                {
                    slots[fi] = Some(i);
                    used[i] = true;
                }
            }
        }
    }
    // positional fill over untagged arguments
    let mut next_formal = 0usize;
    for (i, (tag, _)) in parts.iter().enumerate() {
        if used[i] || tag.is_some() {
            continue;
        }
        while next_formal < 2 && slots[next_formal].is_some() {
            next_formal += 1;
        }
        if next_formal < 2 {
            slots[next_formal] = Some(i);
            used[i] = true;
        }
    }
    // x unfilled — GNU names the first supplied tag exactly
    if slots[0].is_none() {
        let first_tag = parts
            .iter()
            .find_map(|(t, _)| t.clone())
            .unwrap_or_default();
        return Err(EvalError::Condition(format!(
            "supplied argument name '{first_tag}' does not match 'x'"
        ))
        .into());
    }
    // GNU forces both formals through the validation lattice —
    // an empty matched argument reports its 1-based call position
    // exactly as the forcing order arranges.
    for (fi, slot) in slots.iter().enumerate() {
        if let Some(pi) = slot
            && parts[*pi].1 == ValueId::MISSING
        {
            return Err(EvalError::Condition(format!("argument {} is empty", pi + 1)).into());
        }
        let _ = fi;
    }
    let x_expr = parts[slots[0].unwrap()].1;
    let x_evaled = eval(heap, interner, x_expr, caller_env)?;
    let x = force_if_promise(heap, interner, x_evaled)?;
    // the internal-generic arrangement — classed input dispatches
    // with every original argument forwarded exactly as GNU
    let x_classes = class_vector(heap, interner, x);
    if !x_classes.is_empty() {
        for class in &x_classes {
            let method_sym = interner.intern_symbol(&format!("anyNA.{class}"));
            // GNU's R_LookupMethod chain walk exactly — the unified
            // environment lookup reading ordered and hashed frames alike,
            // exactly as methods defined in the hashed .GlobalEnv resolve.
            let mut found_method = None;
            if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
                let forced = force_if_promise(heap, interner, binding.value)?;
                if matches!(heap.object(forced), Some(RObject::Closure { .. })) {
                    found_method = Some(forced);
                }
            }
            if let Some(method) = found_method {
                // forward the call with x's value substituted —
                // the remaining tags ride through exactly as the
                // internal generic arranges
                let mut arg_node = ValueId::NIL;
                for (tag, expr) in parts.iter().rev() {
                    let carried = if *expr == x_expr {
                        heap.alloc(RObject::Promise {
                            expr: x,
                            env: caller_env,
                            value: x,
                        })
                    } else {
                        *expr
                    };
                    let tag_obj = match tag {
                        Some(t) => {
                            let sym = interner.intern_symbol(t);
                            heap.alloc(RObject::Symbol {
                                name: sym,
                                value: ValueId::NIL,
                                internal: ValueId::NIL,
                            })
                        }
                        None => ValueId::NIL,
                    };
                    arg_node = heap.alloc(RObject::Pairlist {
                        car: carried,
                        cdr: arg_node,
                        tag: tag_obj,
                    });
                }
                if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned()
                {
                    let applied = r_core::eval::apply_closure_public(
                        heap, interner, formals, body, env, arg_node, caller_env,
                    )?;
                    return force_if_promise(heap, interner, applied);
                }
            }
        }
    }
    // unused named arguments error with their deparsed lattice
    for (i, (tag, expr)) in parts.iter().enumerate() {
        if !used[i]
            && let Some(name) = tag
        {
            let deparsed = r_core::print::deparse(heap, interner, *expr);
            return Err(
                EvalError::Condition(format!("unused argument ({name} = {deparsed})")).into(),
            );
        }
    }
    // GNU's recursive formal exactly: defaulting FALSE, coerced
    // logically, the first element deciding — list and pairlist
    // elements counting non-recursively only when the element itself
    // is scalar missing, recursion descending fully exactly as
    // do_anyNA arranges.
    let recursive = if let Some(ri) = slots[1] {
        let rv = eval(heap, interner, parts[ri].1, caller_env)?;
        let rv = force_if_promise(heap, interner, rv)?;
        crate::primitives::coercion::first_as_logical(heap, rv)
            .map(|v| v != 0)
            .unwrap_or(false)
    } else {
        false
    };
    let found = if get_attrib(heap, interner, x, "class").is_some() {
        anyna_class_fallback(heap, interner, x, caller_env)?
    } else if recursive {
        anyna_recursive_scan(heap, interner, x, caller_env)?
    } else {
        crate::primitives::types::any_na_scan(heap, interner, x, false)
    };
    Ok(heap.alloc(RObject::Logical(vec![found as i32])))
}

// GNU cum.c computes each component first. Only components that end in
// NaN need the second pass to distinguish ordinary NaN from R's NA.
fn cumulative_complex(
    values: &[r_core::object::RComplex],
    product: bool,
) -> Vec<r_core::object::RComplex> {
    use r_core::object::{NA_REAL_BITS, RComplex, is_na_real};

    let mut acc = RComplex {
        r: if product { 1.0 } else { 0.0 },
        i: 0.0,
    };
    let mut out = Vec::with_capacity(values.len());
    for z in values {
        acc = if product {
            RComplex {
                r: z.r * acc.r - z.i * acc.i,
                i: z.r * acc.i + z.i * acc.r,
            }
        } else {
            RComplex {
                r: acc.r + z.r,
                i: acc.i + z.i,
            }
        };
        out.push(acc);
    }
    if acc.r.is_nan() || acc.i.is_nan() {
        let mut missing = None;
        for (z, result) in values.iter().zip(&mut out) {
            if is_na_real(z.r) || is_na_real(z.i) {
                missing = Some(f64::from_bits(NA_REAL_BITS));
            } else if missing.is_none() && (z.r.is_nan() || z.i.is_nan()) {
                missing = Some(f64::NAN);
            }
            if let Some(value) = missing {
                if acc.r.is_nan() {
                    result.r = value;
                }
                if acc.i.is_nan() {
                    result.i = value;
                }
            }
        }
    }
    out
}

pub(super) fn cumsum_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU's cumulative forms are Math-group internal generics exactly as
    // the elementary unary lattice: classed inputs dispatch before the
    // numeric cumulative fallback consumes them.
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", id, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if id == CUMVAR {
        if matches!(heap.object(operands[0]), Some(RObject::Complex(_))) {
            return Err(EvalError::TypeError("'cumvar' not defined for complex numbers").into());
        }
        let input = reals_of_value(heap, operands[0])?;
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut sum = 0.0;
        let mut m2 = 0.0;
        let mut missing = false;
        let mut out = Vec::with_capacity(input.len());
        for (i, x) in input.into_iter().enumerate() {
            missing |= x.to_bits() == r_core::object::NA_REAL_BITS;
            let n = i as f64 + 1.0;
            sum += x;
            let variance = if i == 0 || missing {
                na
            } else {
                let delta = n * x - sum;
                m2 += delta * delta / (n * i as f64);
                m2 / i as f64
            };
            out.push(variance);
        }
        let result = heap.alloc(RObject::Real(out));
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let int_input = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Logical(_))
    );
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        if id == CUMMIN || id == CUMMAX {
            let name = if id == CUMMIN { "cummin" } else { "cummax" };
            return Err(
                EvalError::Condition(format!("'{name}' not defined for complex numbers")).into(),
            );
        }
        let out = cumulative_complex(vals, id == CUMPROD);
        let result = heap.alloc(RObject::Complex(out));
        // GNU's cumulative attribute lattice exactly as do_cum arranges:
        // names ride the accumulated vector while dimensions, class, and
        // every other attribute drop.
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let roots = heap.eval.eval_roots.frame();
    let source = roots.protect(operands[0]);
    let input = if int_input || matches!(heap.object(source), Some(RObject::Real(_))) {
        source
    } else {
        coercion::coerce_double(heap, interner, source, Some(caller_env))?
    };
    let raw: Vec<(f64, bool)> = match heap.object(input) {
        Some(RObject::Integer(_v)) | Some(RObject::Logical(_v)) => {
            let v = match heap.object(operands[0]) {
                Some(RObject::Integer(iv)) => iv.clone(),
                Some(RObject::Logical(lv)) => lv.clone(),
                _ => Vec::new(),
            };
            v.iter()
                .map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        (0.0, true)
                    } else {
                        (*x as f64, false)
                    }
                })
                .collect()
        }
        Some(RObject::Real(v)) => v.iter().map(|x| (*x, x.is_nan())).collect(),
        _ => return Err(EvalError::TypeError("cumulative requires numeric").into()),
    };
    // GNU's integer accumulation exactly — cumsum accumulates in the
    // integer lattice with the checked arithmetic yielding NA on
    // overflow exactly as the integer arithmetic arrangement, the
    // missing values poisoning forward.
    if int_input && id == CUMSUM {
        let ints_in: Vec<i32> = match heap.object(operands[0]) {
            Some(RObject::Integer(iv)) => iv.clone(),
            Some(RObject::Logical(lv)) => lv.clone(),
            _ => Vec::new(),
        };
        let mut outi: Vec<i32> = Vec::with_capacity(ints_in.len());
        let mut acci: i32 = 0;
        let mut poisoned = false;
        for v in &ints_in {
            if *v == r_core::object::NA_INTEGER {
                poisoned = true;
            }
            if poisoned {
                outi.push(r_core::object::NA_INTEGER);
                continue;
            }
            acci = match acci.checked_add(*v) {
                Some(total) if total != r_core::object::NA_INTEGER => total,
                _ => {
                    signal_warning(
                        heap,
                        interner,
                        "integer overflow in 'cumsum'; use 'cumsum(as.numeric(.))'",
                        caller_env,
                    )?;
                    poisoned = true;
                    r_core::object::NA_INTEGER
                }
            };
            outi.push(acci);
        }
        let result = heap.alloc(RObject::Integer(outi));
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let mut out: Vec<f64> = Vec::with_capacity(raw.len());
    let mut acc: Option<f64> = None;
    let mut poisoned = false;
    for (v, is_na) in &raw {
        if *is_na {
            poisoned = true;
        }
        if poisoned {
            out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
            continue;
        }
        acc = Some(match (acc, id) {
            (None, _) => *v,
            (Some(a), CUMSUM) => a + v,
            (Some(a), CUMPROD) => a * v,
            (Some(a), CUMMIN) => a.min(*v),
            (Some(a), _) => a.max(*v),
        });
        out.push(acc.unwrap_or(*v));
    }
    // Type fidelity exactly as GNU: cummin/cummax keep integer for
    // integer/logical input; cumsum integer stays integer; cumprod
    // is always double.
    let keep_int = int_input && id != CUMPROD;
    if keep_int {
        let ints: Vec<i32> = out
            .iter()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    *v as i32
                }
            })
            .collect();
        let result = heap.alloc(RObject::Integer(ints));
        return if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            Ok(copy_with_attrib(heap, interner, result, "names", names)?)
        } else {
            Ok(result)
        };
    }
    let result = heap.alloc(RObject::Real(out));
    if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
        Ok(copy_with_attrib(heap, interner, result, "names", names)?)
    } else {
        Ok(result)
    }
}

pub(super) fn is_finite_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's documented matrix: NA answers FALSE for all three;
    // is.nan is TRUE for NaN but FALSE for NA — the low-word payload
    // distinction exactly as R_IsNA/R_IsNaN arrange. Complex values
    // classify componentwise exactly as do_isnan/do_isfinite/do_isinfinite.
    let generic = match id {
        IS_FINITE => "is.finite",
        IS_INFINITE => "is.infinite",
        _ => "is.nan",
    };
    let probe = dispatch_or_eval_probe(heap, interner, generic, args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
    let x = operands[0];
    let classify = |v: f64| -> (bool, bool, bool) {
        // (finite, infinite, nan)
        if v.is_nan() {
            (false, false, r_core::object::is_nan_real(v))
        } else if v.is_infinite() {
            (false, true, false)
        } else {
            (true, false, false)
        }
    };
    let out: Vec<i32> = match heap.object(x) {
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|&v| {
                let (fin, inf, nan) = classify(v);
                let answer = match id {
                    IS_FINITE => fin,
                    IS_INFINITE => inf,
                    _ => nan,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|z| {
                let answer = match id {
                    IS_FINITE => z.r.is_finite() && z.i.is_finite(),
                    IS_INFINITE => {
                        !((z.r.is_nan() || z.r.is_finite()) && (z.i.is_nan() || z.i.is_finite()))
                    }
                    _ => r_core::object::is_nan_real(z.r) || r_core::object::is_nan_real(z.i),
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| {
                let missing = v == r_core::object::NA_INTEGER;
                let answer = match id {
                    IS_FINITE => !missing,
                    _ => false,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                let missing = v == r_core::object::NA_INTEGER;
                let answer = match id {
                    IS_FINITE => !missing,
                    _ => false,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::String(vals)) => vals.iter().map(|_| 0).collect(),
        Some(RObject::Raw(vals)) => vals.iter().map(|_| 0).collect(),
        Some(RObject::Nil) | None => Vec::new(),
        Some(other) => {
            let type_name = match other {
                RObject::List(_) => "list",
                RObject::Pairlist { .. } => "pairlist",
                RObject::Closure { .. } => "closure",
                RObject::Primitive(id) => id.type_name(),
                RObject::Environment { .. } => "environment",
                RObject::Symbol { .. } => "symbol",
                RObject::Language { .. } => "language",
                RObject::Expression(_) => "expression",
                RObject::S4Object => "S4",
                _ => "unknown",
            };
            return Err(EvalError::Condition(format!(
                "default method not implemented for type '{type_name}'"
            ))
            .into());
        }
    };
    // GNU's copyDimAndNames lattice exactly as the unary is.* predicates
    // arrange: dimensions, dimnames, and names ride the logical result.
    let mut result = heap.alloc(RObject::Logical(out));
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, x, attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

pub(super) fn diff_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(result) = try_method_dispatch(heap, interner, "diff", args, caller_env)? {
        return Ok(result);
    }
    // GNU's diff(x, lag, differences): successive lagged differences
    // with unique-prefix partial matching exactly as matchArgs.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let arg_of = |name: &str, position: usize| -> Option<ValueId> {
        named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .or_else(|| {
                let partials: Vec<ValueId> = named
                    .iter()
                    .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                    .map(|(_, v)| *v)
                    .collect();
                if partials.len() == 1 {
                    Some(partials[0])
                } else {
                    None
                }
            })
            .or_else(|| positional.get(position).copied())
    };
    let x_value = arg_of("x", 0).ok_or(EvalError::TypeError("diff requires an input vector"))?;
    // GNU's integer lattice exactly — integer and logical inputs
    // difference in the integer lattice, logicals coercing through
    // their integer coding exactly as the arithmetic arrangement.
    let integer_input: Option<Vec<i32>> = match heap.object(x_value) {
        Some(RObject::Integer(vals)) => Some(vals.clone()),
        Some(RObject::Logical(vals)) => Some(vals.clone()),
        _ => None,
    };
    if let Some(mut xs_int) = integer_input {
        let lag = match arg_of("lag", 1) {
            Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
            None => 1,
        }
        .max(1);
        let differences = match arg_of("differences", 2) {
            Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
            None => 1,
        };
        for _ in 0..differences {
            if xs_int.len() <= lag {
                xs_int.clear();
                break;
            }
            xs_int = xs_int[lag..]
                .iter()
                .zip(xs_int[..xs_int.len() - lag].iter())
                .map(|(a, b)| {
                    // GNU's overflow lattice exactly — the checked
                    // subtraction yielding NA exactly as the integer
                    // arithmetic overflow arrangement.
                    if *a == r_core::object::NA_INTEGER || *b == r_core::object::NA_INTEGER {
                        r_core::object::NA_INTEGER
                    } else {
                        a.checked_sub(*b).unwrap_or(r_core::object::NA_INTEGER)
                    }
                })
                .collect();
        }
        return Ok(heap.alloc(RObject::Integer(xs_int)));
    }
    let mut xs = reals_of_value(heap, x_value).map_err(RSignal::from)?;
    let lag = match arg_of("lag", 1) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
        None => 1,
    }
    .max(1);
    let differences = match arg_of("differences", 2) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
        None => 1,
    };
    for _ in 0..differences {
        if xs.len() <= lag {
            xs.clear();
            break;
        }
        xs = xs[lag..]
            .iter()
            .zip(xs[..xs.len() - lag].iter())
            .map(|(a, b)| a - b)
            .collect();
    }
    Ok(heap.alloc(RObject::Real(xs)))
}

pub(super) fn re_c_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["z"])?;
    let operand = matched[0].ok_or(EvalError::TypeError(
        "argument \"z\" is missing, with no default",
    ))?;
    let operands = vec![operand];
    if let Some(value) =
        dispatch::group_method(heap, interner, "Complex", id, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    // A missing noncomplex value has a zero imaginary component. General
    // complex coercion would turn it into a pair of missing values.
    let real_input = matches!(
        heap.object(operand),
        Some(RObject::Logical(_) | RObject::Integer(_) | RObject::Real(_))
    );
    let vals = as_complex_vec(heap, interner, operand).map_err(RSignal::from)?;
    let out: Vec<f64> = vals
        .iter()
        .map(|z| match id {
            RE_C => z.r,
            IM_C if real_input => 0.0,
            IM_C => z.i,
            MOD_C => z.r.hypot(z.i),
            _ => z.i.atan2(z.r),
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    // GNU's attribute discipline exactly: the complex extractors
    // carry the input's attribute chain — dim and dimnames of
    // matrix inputs surviving extraction.
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    Ok(result)
}

pub(super) fn conj_c_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["z"])?;
    let operand = matched[0].ok_or(EvalError::TypeError(
        "argument \"z\" is missing, with no default",
    ))?;
    let operands = vec![operand];
    if let Some(value) = dispatch::group_method(
        heap, interner, "Complex", CONJ_C, args, caller_env, &operands,
    )? {
        return Ok(value);
    }
    let vals = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
    let out: Vec<r_core::object::RComplex> = vals
        .iter()
        .map(|z| r_core::object::RComplex { r: z.r, i: -z.i })
        .collect();
    let result = heap.alloc(RObject::Complex(out));
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    Ok(result)
}

pub(super) fn log_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's log lattice exactly — match formal names (x, base) like
    // do_log's matchArgs before deciding between unary natural log and
    // two-argument base-log division.
    let raw_matched = r_core::prim::match_raw_args(heap, interner, args, &["x", "base"])?;
    if raw_matched[0].is_none() {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    if raw_matched[1].is_some() {
        let matched = eval_matched_args(heap, interner, args, caller_env, &["x", "base"])?;
        let x_val = matched[0].ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))?;
        let b_val = matched[1].ok_or(EvalError::TypeError(
            "argument \"base\" is missing, with no default",
        ))?;
        let operands = vec![x_val, b_val];
        // GNU's do_log arrangement exactly — classed operands dispatch
        // the Math group before the default math2 computation answers,
        // exactly as the general path arranges.
        if let Some(value) =
            dispatch::group_method(heap, interner, "Math", id, args, caller_env, &operands)?
        {
            return Ok(value);
        }
        if matches!(heap.object(operands[0]), Some(RObject::Complex(_)))
            || matches!(heap.object(operands[1]), Some(RObject::Complex(_)))
        {
            let to_complex =
                |heap: &Heap, val: ValueId| -> Result<Vec<r_core::object::RComplex>, EvalError> {
                    match heap.object(val) {
                        Some(RObject::Complex(v)) => Ok(v.clone()),
                        Some(RObject::Real(_))
                        | Some(RObject::Integer(_))
                        | Some(RObject::Logical(_)) => {
                            let reals = reals_of_value(heap, val)?;
                            Ok(reals
                                .into_iter()
                                .map(|r| {
                                    if r.is_nan() {
                                        r_core::object::RComplex { r, i: r }
                                    } else {
                                        r_core::object::RComplex { r, i: 0.0 }
                                    }
                                })
                                .collect())
                        }
                        _ => Err(EvalError::TypeError(
                            "non-numeric argument to mathematical function",
                        )),
                    }
                };
            let xs = to_complex(heap, operands[0]).map_err(RSignal::from)?;
            let bs = to_complex(heap, operands[1]).map_err(RSignal::from)?;
            if xs.is_empty() || bs.is_empty() {
                let result = heap.alloc(RObject::Complex(Vec::new()));
                return Ok(if xs.is_empty() {
                    shallow_duplicate_attrib(heap, result, operands[0])
                } else {
                    result
                });
            }
            let clog = |z: r_core::object::RComplex| -> r_core::object::RComplex {
                if z.r.is_nan() || z.i.is_nan() {
                    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
                    r_core::object::RComplex { r: na, i: na }
                } else {
                    r_core::object::RComplex {
                        r: complex_ops::log_abs(z),
                        i: z.i.atan2(z.r),
                    }
                }
            };
            let out_len = xs.len().max(bs.len());
            let out: Vec<r_core::object::RComplex> = (0..out_len)
                .map(|i| complex_ops::divide(clog(xs[i % xs.len()]), clog(bs[i % bs.len()])))
                .collect();
            let result = heap.alloc(RObject::Complex(out));
            return Ok(math2_attrib(
                heap,
                result,
                operands[0],
                operands[1],
                out_len,
                xs.len(),
                bs.len(),
            ));
        }
        let xs = match reals_of_value(heap, operands[0]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RSignal::Error(EvalError::TypeError(
                    "non-numeric argument to mathematical function",
                )));
            }
        };
        let bs = match reals_of_value(heap, operands[1]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RSignal::Error(EvalError::TypeError(
                    "non-numeric argument to mathematical function",
                )));
            }
        };
        // GNU's SETUP_Math2 empty lattice exactly — either operand empty
        // answering the empty real vector, the first operand's attribute
        // chain riding only when the first operand itself is empty.
        if xs.is_empty() || bs.is_empty() {
            let result = heap.alloc(RObject::Real(Vec::new()));
            return Ok(if xs.is_empty() {
                shallow_duplicate_attrib(heap, result, operands[0])
            } else {
                result
            });
        }
        let out_len = xs.len().max(bs.len());
        let out: Vec<f64> = (0..out_len)
            .map(|i| xs[i % xs.len()].ln() / bs[i % bs.len()].ln())
            .collect();
        let result = heap.alloc(RObject::Real(out));
        // GNU's FINISH_Math2 arrangement exactly — the recycled output
        // length selecting the attribute chain it matches, ties favoring
        // the first operand.
        return Ok(math2_attrib(
            heap,
            result,
            operands[0],
            operands[1],
            out_len,
            xs.len(),
            bs.len(),
        ));
    }
    math_unary(heap, interner, id, args, caller_env)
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
