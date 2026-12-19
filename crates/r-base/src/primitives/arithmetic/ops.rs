use super::super::*;
use super::attributes::{
    PairlistVisited, install_attribute_in_place, prepare_binary_operands,
    propagate_arithmetic_attributes, propagate_attributes,
};
use super::complex::complex_arithmetic;
use super::numeric::{NumericInput, fold_real_arithmetic, fold_recycled, numeric_input};

/// Evaluate every actual operand of an Ops call before entering the
/// primitive body. GNU builtins evaluate the whole actual-argument spine;
/// do_arith/do_relop then attempt group dispatch before checking binary
/// arity. That ordering is observable because a one-argument dispatched
/// method can simply leave its second formal missing.
pub(super) fn eval_ops_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    roots: &r_core::roots::RootFrame,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    let mut visited = PairlistVisited::new();
    while cursor != ValueId::NIL && visited.visit(cursor) {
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
pub(super) fn difftime_seconds(
    heap: &mut Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> EvalResult {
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

/// Unary `+x` and `-x` arithmetic handling extracted from `arithmetic`.
fn unary_arithmetic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    unary: Vec<ValueId>,
    caller_env: ValueId,
) -> EvalResult {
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
        if let Some(routed) = eval_ops_method_call(heap, interner, method, op, &raw, 1, caller_env)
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
    match operand {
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
    }
}

/// Convert a POSIXlt operand to POSIXct epochs while preserving tzone and year names.
fn convert_posixlt_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    original: ValueId,
    epochs: Vec<f64>,
) -> Result<ValueId, RSignal> {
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
            let tz_scalar = heap.alloc(RObject::String(vec![interner.intern_string(&first)]));
            ct = copy_with_attrib(heap, interner, ct, "tzone", tz_scalar).map_err(RSignal::from)?;
        }
    }
    if let Some(RObject::List(fields)) = heap.object(original).cloned() {
        let names_attr = get_attrib(heap, interner, original, "names").unwrap_or(ValueId::NIL);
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
            ct =
                copy_with_attrib(heap, interner, ct, "names", elem_names).map_err(RSignal::from)?;
        }
    }
    Ok(ct)
}

/// Stamp `difftime` class and units attributes onto an arithmetic result when applicable.
fn stamp_difftime_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    duration_units: Option<String>,
) -> ValueId {
    if let Some(units) = duration_units {
        let class = heap.alloc(RObject::String(vec![interner.intern_string("difftime")]));
        let units = heap.alloc(RObject::String(vec![interner.intern_string(&units)]));
        install_attribute_in_place(heap, interner, result, "class", class);
        install_attribute_in_place(heap, interner, result, "units", units);
    }
    result
}

/// Fold integer arithmetic (excluding `/` and `^` and `%/%`), returning the
/// result vector and whether signed overflow or `INT_MIN` occurred.
fn fold_integer_values(op: PrimitiveId, a: &[i32], b: &[i32]) -> (Vec<i32>, bool) {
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
    (folded, overflowed)
}

struct DatetimeRealContext {
    left_classed: bool,
    right_classed: bool,
    left_posix: bool,
    right_posix: bool,
    right_dt: bool,
    duration_units: Option<String>,
}

/// Apply Date/POSIXt attribute propagation, error matrix checks, and difftime
/// stamping to a real arithmetic result.
fn finish_datetime_real_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    operands: &[ValueId],
    ctx: DatetimeRealContext,
    result: ValueId,
) -> EvalResult {
    let DatetimeRealContext {
        left_classed,
        right_classed,
        left_posix,
        right_posix,
        right_dt,
        duration_units,
    } = ctx;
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
        return Err(
            EvalError::Condition("can only subtract from \"POSIXt\" objects".to_string()).into(),
        );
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
        let mut with_class =
            copy_with_attrib(heap, interner, bare, "class", class).map_err(RSignal::from)?;
        with_class =
            copy_with_attrib(heap, interner, with_class, "units", units).map_err(RSignal::from)?;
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
        return Err(
            EvalError::Condition(format!("{op_text} not defined for \"Date\" objects")).into(),
        );
    }
    if right_date && !left_date && op == SUB {
        return Err(
            EvalError::Condition("can only subtract from \"Date\" objects".to_string()).into(),
        );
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
        let stripped = remove_attrib(heap, interner, result, "class").map_err(RSignal::from)?;
        let class = heap.alloc(RObject::String(vec![interner.intern_string("difftime")]));
        let units = heap.alloc(RObject::String(vec![interner.intern_string("days")]));
        let with_class =
            copy_with_attrib(heap, interner, stripped, "class", class).map_err(RSignal::from)?;
        return copy_with_attrib(heap, interner, with_class, "units", units).map_err(RSignal::from);
    }
    Ok(stamp_difftime_result(
        heap,
        interner,
        result,
        duration_units,
    ))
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
        return unary_arithmetic(heap, interner, op, args, unary, caller_env);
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
            *operand = convert_posixlt_operand(heap, interner, original, epochs)?;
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
        return Ok(stamp_difftime_result(
            heap,
            interner,
            result,
            duration_units,
        ));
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
            let (folded, overflowed) = fold_integer_values(op, a, b);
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
            Ok(stamp_difftime_result(
                heap,
                interner,
                result,
                duration_units,
            ))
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
                    conditions::signal_warning(
                        heap,
                        interner,
                        "probable complete loss of accuracy in modulus",
                        caller_env,
                    )?;
                }
            }
            finish_datetime_real_result(
                heap,
                interner,
                op,
                &operands,
                DatetimeRealContext {
                    left_classed,
                    right_classed,
                    left_posix,
                    right_posix,
                    right_dt,
                    duration_units,
                },
                result,
            )
        }
    }
}
