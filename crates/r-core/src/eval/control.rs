//! Control-flow special forms (`{`, `if`, `while`, `repeat`, `for`),
//! condition truthiness, and loop sequence expansion.

use super::*;

/// `{ ... }` — sequence evaluation in the same environment, value and
/// visibility of the last expression; empty blocks yield NIL exactly as the
/// primitive implementation this core form replaces.
pub fn brace_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    brace_form_at(heap, interner, args, caller_env, ValueId::NIL)
}

pub(super) fn brace_form_at(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let (parts, roots) = control_args(heap, args, caller_env);
    eval_block(
        heap,
        interner,
        call_expr,
        &parts,
        &roots,
        |heap, names, &expr| eval(heap, names, expr, caller_env),
    )
}

// A compiled block must expose the same statement locations and collection
// points as the interpreter, including on exits through condition handlers.
pub(super) fn eval_block<T>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    call_expr: ValueId,
    steps: &[T],
    roots: &crate::roots::RootFrame,
    mut execute: impl FnMut(&mut Heap, &mut SymbolInterner, &T) -> EvalResult,
) -> EvalResult {
    let refs = crate::attrib::get_attrib(heap, interner, call_expr, "srcref");
    let previous = heap.eval.current_srcref;
    roots.protect_all(&[previous, call_expr]);
    if let Some(refs) = refs {
        roots.protect(refs);
    }
    for (idx, step) in steps.iter().enumerate() {
        if let Some(RObject::List(items)) = refs.and_then(|id| heap.object(id))
            && let Some(&sr) = items.get(idx + 1)
        {
            heap.eval.current_srcref = sr;
        }
        let result = execute(heap, interner, step);
        if result.is_err() || idx + 1 == steps.len() {
            heap.eval.current_srcref = previous;
            return result;
        }
        collect_between_statements(heap);
    }
    Ok(ValueId::NIL)
}

/// Scalar logical test for callers without a string interner.
pub fn truthy(heap: &Heap, value: ValueId) -> Result<bool, RSignal> {
    condition_truth(heap, None, value)
}

/// GNU's asLogicalNoNA tests length before coercion. Only a logical NA
/// gets the missing-value diagnostic; coercions producing NA are invalid.
pub(super) fn condition_truth(
    heap: &Heap,
    interner: Option<&SymbolInterner>,
    test: ValueId,
) -> Result<bool, RSignal> {
    use crate::object::{EnvFrame, NA_INTEGER};
    const INVALID: EvalError = EvalError::TypeError("argument is not interpretable as logical");
    let zero = EvalError::TypeError("argument is of length zero");
    if matches!(test, ValueId::NIL | ValueId::EMPTY_ENV) {
        return Err(zero.into());
    }
    let object = heap.object(test).ok_or(INVALID)?;
    // Only 0, 1 or many matters. Do not traverse a long pairlist or
    // materialize an ALTREP vector just to reject a multi-element test.
    let len = match object {
        RObject::Nil => 0,
        RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. } => {
            1 + usize::from(*cdr != ValueId::NIL)
        }
        RObject::Environment { frame, .. } => match frame {
            EnvFrame::Empty => 0,
            EnvFrame::Single(_) => 1,
            EnvFrame::List(bindings) => bindings.as_slice().len(),
            EnvFrame::Hash(bindings) => bindings.entries().take(2).count(),
        },
        _ => crate::altrep::vector_len(object).unwrap_or(1),
    };
    match len {
        0 => return Err(zero.into()),
        1 => {}
        _ => return Err(EvalError::TypeError("the condition has length > 1").into()),
    }
    let object = crate::altrep::read_object(object).ok_or(INVALID)?;
    match object.as_object() {
        RObject::Logical(v) if v[0] == NA_INTEGER => {
            Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into())
        }
        RObject::Logical(v) | RObject::Integer(v) if v[0] != NA_INTEGER => Ok(v[0] != 0),
        RObject::Real(v) if !v[0].is_nan() => Ok(v[0] != 0.0),
        RObject::Complex(v) if !v[0].r.is_nan() && !v[0].i.is_nan() => {
            Ok(v[0].r != 0.0 || v[0].i != 0.0)
        }
        RObject::Raw(v) => Ok(v[0] != 0),
        RObject::String(v) => match interner.map(|names| names.string_text(v[0])) {
            Some("TRUE" | "True" | "true" | "T") => Ok(true),
            Some("FALSE" | "False" | "false" | "F") => Ok(false),
            _ => Err(INVALID.into()),
        },
        _ => Err(INVALID.into()),
    }
}

fn eval_loop_input(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = node::eval_loop_part(heap, interner, expr, caller_env, None)?;
    force_if_promise(heap, interner, value)
}

/// Evaluate only the chosen branch. A false test without an alternative
/// yields invisible NULL.
pub fn if_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("if arity").into());
    }
    let value = eval(heap, interner, parts[0], caller_env)?;
    let test = force_if_promise(heap, interner, value)?;
    if condition_truth(heap, Some(interner), test)? {
        eval(heap, interner, parts[1], caller_env)
    } else if parts.len() == 3 {
        eval(heap, interner, parts[2], caller_env)
    } else {
        heap.eval.visible = false;
        Ok(ValueId::NIL)
    }
}

fn invisible_nil(heap: &mut Heap) -> ValueId {
    heap.eval.visible = false;
    ValueId::NIL
}

/// `while (test) body` with collection opportunities after each body
/// evaluation. Test and body results are dead before the safepoint; only
/// control-flow payloads crossing the iteration receive temporary roots.
pub fn while_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("while arity").into());
    }
    let code = jit::program(heap, interner, parts[1], parts[1], jit::Trigger::Loop);
    run_while(
        heap,
        interner,
        caller_env,
        parts[1],
        code.as_deref(),
        |heap, interner| {
            let test = eval_loop_input(heap, interner, parts[0], caller_env)?;
            condition_truth(heap, Some(interner), test)
        },
    )
}

// A verified bytecode loop shares the evaluator's interrupt, GC and unwind
// boundaries. The condition callback runs inside the loop control frame.
pub(super) fn run_while(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    body: ValueId,
    code: Option<&jit::Instruction>,
    mut condition: impl FnMut(&mut Heap, &mut SymbolInterner) -> Result<bool, RSignal>,
) -> EvalResult {
    loop {
        // break/next in the test belong to this loop, even when another
        // loop is active in the same environment.
        heap.eval.loop_frames.push(caller_env);
        let outcome = match condition(heap, interner) {
            Ok(true) => Some(node::eval_loop_part(heap, interner, body, caller_env, code)),
            Ok(false) => None,
            Err(signal) => Some(Err(signal)),
        };
        heap.eval.loop_frames.pop();
        let Some(outcome) = outcome else {
            return Ok(invisible_nil(heap));
        };
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => return Ok(invisible_nil(heap)),
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// `repeat body` — an unconditional loop; only `break` exits.
pub fn repeat_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 1 {
        return Err(EvalError::UnsupportedForm("repeat arity").into());
    }
    let code = jit::program(heap, interner, parts[0], parts[0], jit::Trigger::Loop);
    loop {
        heap.eval.loop_frames.push(caller_env);
        let outcome = node::eval_loop_part(heap, interner, parts[0], caller_env, code.as_deref());
        heap.eval.loop_frames.pop();
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => return Ok(invisible_nil(heap)),
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// GNU's do_for factor coercion: `for` iterates a factor through
/// asCharacterFactor, binding the level labels rather than the codes.
pub(crate) fn factor_as_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    seq: ValueId,
) -> ValueId {
    let is_factor = crate::attrib::get_attrib(heap, interner, seq, "class")
        .map(|class| crate::attrib::string_vec(heap, interner, class))
        .is_some_and(|classes| classes.iter().any(|c| c == "factor"));
    let Some(RObject::Integer(codes)) = heap.object(seq).filter(|_| is_factor).cloned() else {
        return seq;
    };
    let levels = crate::attrib::get_attrib(heap, interner, seq, "levels")
        .map(|levels| crate::attrib::string_vec(heap, interner, levels))
        .unwrap_or_default();
    let na = interner.intern_string("\0NA");
    let labels = codes
        .iter()
        .map(|&code| {
            if code == crate::object::NA_INTEGER || code < 1 {
                na
            } else {
                levels
                    .get(code as usize - 1)
                    .map_or(na, |label| interner.intern_string(label))
            }
        })
        .collect();
    heap.alloc(RObject::String(labels))
}

/// Copy integer payloads before the body can change the source, boxing
/// elements on demand. Root pending reference elements across iterations.
pub fn for_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 3 {
        return Err(EvalError::UnsupportedForm("for arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        _ => return Err(EvalError::TypeError("for variable must be a symbol").into()),
    };
    let seq = eval_loop_input(heap, interner, parts[1], caller_env)?;
    run_for(
        heap,
        interner,
        caller_env,
        sym,
        seq,
        (parts[2], None),
        |heap, _, element| {
            env::define(heap, caller_env, sym, element)
                .map_err(|_| RSignal::error(EvalError::UnsupportedForm("for define")))
        },
    )
}

pub(super) fn run_for(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: SymId,
    seq: ValueId,
    (body, imported): (ValueId, Option<&jit::Instruction>),
    mut bind: impl FnMut(&mut Heap, &mut SymbolInterner, ValueId) -> Result<(), RSignal>,
) -> EvalResult {
    let seq = factor_as_character(heap, interner, seq);
    enum IterationValues {
        Integers(Vec<i32>),
        Reals(Vec<f64>),
        Compact { first: i32, increment: i32 },
        References(Vec<ValueId>),
    }
    let (elements, len, _reference_roots) = match heap.object(seq) {
        Some(RObject::Real(values)) => {
            heap.check_allocation(values.len(), size_of::<f64>())?;
            (IterationValues::Reals(values.clone()), values.len(), None)
        }
        Some(RObject::Integer(values)) => (
            IterationValues::Integers(values.clone()),
            values.len(),
            None,
        ),
        Some(RObject::Altrep(provider)) => match provider.compact_integer_sequence() {
            Some(compact) => {
                let len = compact.length();
                if compact.fits_dense() && heap.check_allocation(len, size_of::<i32>()).is_ok() {
                    (
                        IterationValues::Integers(compact.integer_values()),
                        len,
                        None,
                    )
                } else {
                    (
                        IterationValues::Compact {
                            first: compact.first(),
                            increment: compact.increment(),
                        },
                        len,
                        None,
                    )
                }
            }
            None => {
                let values = sequence_elements(heap, seq)?;
                let len = values.len();
                (IterationValues::References(values), len, None)
            }
        },
        _ => {
            let elements = sequence_elements(heap, seq).inspect_err(|_| {
                // STARTFOR carries the actual loop call in its constant pool.
                if imported.is_some() {
                    set_error_call(heap, interner, body);
                }
            })?;
            let roots = heap.eval.eval_roots.frame();
            for &value in &elements {
                roots.protect(value);
            }
            let len = elements.len();
            (IterationValues::References(elements), len, Some(roots))
        }
    };
    if len == 0 || imported.is_some() {
        bind(heap, interner, ValueId::NIL)?;
    }
    let compiled = if imported.is_none() {
        jit::program(heap, interner, body, body, jit::Trigger::Loop)
    } else {
        None
    };
    let code = imported.or(compiled.as_deref());
    let numeric = match &elements {
        IterationValues::Integers(v) => Some(jit::LoopValues::Integers(v)),
        IterationValues::Reals(v) => Some(jit::LoopValues::Reals(v)),
        _ => None,
    };
    let mut progress = if let (Some(code), Some(values)) = (code, numeric) {
        let progress = jit::run_numeric_loop(code, heap, interner, caller_env, sym, values);
        if progress.completed != 0 {
            maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
        }
        progress
    } else {
        jit::LoopProgress::default()
    };
    for index in progress.completed..len {
        let element = match &elements {
            IterationValues::Reals(values) => heap.alloc(RObject::Real(vec![values[index]])),
            IterationValues::Integers(values) => heap.alloc(RObject::Integer(vec![values[index]])),
            IterationValues::Compact {
                first, increment, ..
            } => {
                let value = (i64::from(*first) + (index as i64) * i64::from(*increment)) as i32;
                heap.alloc(RObject::Integer(vec![value]))
            }
            IterationValues::References(values) => values[index],
        };
        bind(heap, interner, element)?;
        heap.eval.loop_frames.push(caller_env);
        let outcome = match progress.interrupt.take() {
            Some(interrupt) => Err(interrupt),
            None => node::eval_loop_part(heap, interner, body, caller_env, code),
        };
        heap.eval.loop_frames.pop();
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => break,
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
    Ok(invisible_nil(heap))
}

/// Explode a vector into per-element length-one vectors — what for-loop
/// iteration binds. List elements pass through unboxed, exactly GNU.
pub fn sequence_elements(heap: &mut Heap, seq: ValueId) -> Result<Vec<ValueId>, RSignal> {
    let elements: Vec<RObject> = match heap.object(seq) {
        Some(RObject::Real(values)) => values.iter().map(|v| RObject::Real(vec![*v])).collect(),
        Some(RObject::Integer(values)) => {
            values.iter().map(|v| RObject::Integer(vec![*v])).collect()
        }
        Some(RObject::Altrep(provider)) => {
            if let Some(compact) = provider.compact_integer_sequence() {
                let len = compact.length();
                heap.check_allocation(len, size_of::<i32>())?;
                let first = i64::from(compact.first());
                let inc = i64::from(compact.increment());
                (0..len)
                    .map(|i| RObject::Integer(vec![(first + (i as i64) * inc) as i32]))
                    .collect()
            } else {
                let read = crate::prim::read_operand(heap, seq)?;
                match read.as_ref().map(|r| r.as_object()) {
                    Some(RObject::Integer(values)) => {
                        values.iter().map(|v| RObject::Integer(vec![*v])).collect()
                    }
                    Some(RObject::Logical(values)) => {
                        values.iter().map(|v| RObject::Logical(vec![*v])).collect()
                    }
                    Some(RObject::Real(values)) => {
                        values.iter().map(|v| RObject::Real(vec![*v])).collect()
                    }
                    _ => return Err(EvalError::TypeError("invalid for() loop sequence").into()),
                }
            }
        }
        Some(RObject::Logical(values)) => {
            values.iter().map(|v| RObject::Logical(vec![*v])).collect()
        }
        Some(RObject::String(values)) => values.iter().map(|v| RObject::String(vec![*v])).collect(),
        Some(RObject::Complex(values)) => {
            values.iter().map(|v| RObject::Complex(vec![*v])).collect()
        }
        Some(RObject::Raw(values)) => values.iter().map(|v| RObject::Raw(vec![*v])).collect(),
        Some(RObject::List(elements) | RObject::Expression(elements)) => {
            return Ok(elements.clone());
        }
        Some(RObject::Pairlist { .. }) => {
            let mut out = Vec::new();
            let mut cursor = seq;
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                let (car, cdr) = (*car, *cdr);
                // A cyclic pairlist cannot represent a finite sequence.
                if out.len() >= heap.live_count() {
                    return Err(EvalError::TypeError("invalid for() loop sequence").into());
                }
                out.push(car);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            return Ok(out);
        }
        Some(RObject::Nil) | None => return Ok(Vec::new()),
        _ => {
            return Err(EvalError::TypeError("invalid for() loop sequence").into());
        }
    };
    Ok(elements.into_iter().map(|body| heap.alloc(body)).collect())
}
