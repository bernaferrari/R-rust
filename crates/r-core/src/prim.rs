//! The primitive-authoring API — the shared helper layer every builtin
//! implementation consumes: argument evaluation and coercion, vector
//! extraction, scalar reads, and the par() surface constants. These
//! descended from the flat registry exactly as the foundation plan
//! organizes them: authoring utilities are core machinery, not base
//! builtins, so domain crates (r-stats, r-graphics) depend only on
//! r-core and r-math.

use crate::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{AltrepLogicalType, RObject};

/// R's typeof label, including compact vectors without materialization.
pub fn type_name(heap: &Heap, value: ValueId) -> &'static str {
    match heap.object(value) {
        Some(RObject::Nil) => "NULL",
        None if value == ValueId::EMPTY_ENV => "environment",
        None if value == ValueId::MISSING => "symbol",
        None => "NULL",
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            AltrepLogicalType::Integer => "integer",
            AltrepLogicalType::Logical => "logical",
            AltrepLogicalType::Real => "double",
            AltrepLogicalType::Unknown => "unknown",
        },
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) if heap.is_dots(value) => "...",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::Primitive(id)) => id.type_name(),
        // GNU's BCODESXP answers "bytecode" exactly as the compiler
        // package's compiledness probe arranges.
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::S4Object) if !heap.get(value).is_some_and(|slot| slot.flags.s4()) => "object",
        Some(RObject::S4Object) => "S4",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::WeakRef { .. }) => "weakref",
    }
}

/// Brent's cycle detector for singly-linked heap chains (pairlists,
/// language cdr spines, attribute chains, environment enclosures).
#[derive(Clone, Copy)]
pub(crate) struct CycleGuard {
    start: ValueId,
    tortoise: ValueId,
    power: usize,
    steps: usize,
}

impl CycleGuard {
    pub(crate) fn new(start: ValueId) -> Self {
        Self {
            start,
            tortoise: start,
            power: 1,
            steps: 0,
        }
    }

    /// Record advancing from the current node to `next`. Returns `true`
    /// once `next` closes a cycle onto the tortoise.
    pub(crate) fn step_is_cycle(&mut self, next: ValueId) -> bool {
        if next == self.tortoise {
            return true;
        }
        self.steps += 1;
        if self.steps == self.power {
            self.tortoise = next;
            self.power = self.power.saturating_mul(2);
            self.steps = 0;
        }
        false
    }

    /// Record advancing from the current node to `next`. Returns
    /// `Some(unique_len)` once a cycle closes onto the tortoise, where
    /// `unique_len` is the exact count of distinct nodes reachable from
    /// `start` along `step_fn`.
    pub(crate) fn advance(
        &mut self,
        next: ValueId,
        step_fn: impl Fn(ValueId) -> Option<ValueId>,
    ) -> Option<usize> {
        if next == self.tortoise {
            let cycle_len = self.steps + 1;
            let mut p1 = self.start;
            let mut p2 = self.start;
            for _ in 0..cycle_len {
                match step_fn(p2) {
                    Some(n) => p2 = n,
                    None => return Some(cycle_len),
                }
            }
            let mut prefix_len = 0usize;
            while p1 != p2 {
                let (Some(n1), Some(n2)) = (step_fn(p1), step_fn(p2)) else {
                    break;
                };
                p1 = n1;
                p2 = n2;
                prefix_len += 1;
            }
            return Some(prefix_len + cycle_len);
        }
        self.steps += 1;
        if self.steps == self.power {
            self.tortoise = next;
            self.power = self.power.saturating_mul(2);
            self.steps = 0;
        }
        None
    }
}

/// Collect the raw argument expressions of a call without evaluating them —
/// what special forms operate on.
pub fn raw_args(heap: &Heap, mut args: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    let mut cycle = CycleGuard::new(args);
    while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(args) {
        out.push(*car);
        if *cdr == ValueId::NIL {
            break;
        }
        args = *cdr;
        if let Some(unique_len) = cycle.advance(args, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            out.truncate(unique_len);
            break;
        }
    }
    out
}

fn check_materialization(
    heap: &Heap,
    provider: &dyn crate::object::AltrepProvider,
) -> Result<(), EvalError> {
    let width = match provider.logical_type() {
        AltrepLogicalType::Integer | AltrepLogicalType::Logical => size_of::<i32>(),
        AltrepLogicalType::Real => size_of::<f64>(),
        AltrepLogicalType::Unknown => {
            return Err(EvalError::TypeError("invalid ALTREP representation"));
        }
    };
    heap.check_allocation(provider.len(), width)?;
    if provider
        .compact_integer_sequence()
        .is_some_and(|s| !s.fits_dense())
    {
        return Err(EvalError::TypeError("allocation is too large"));
    }
    Ok(())
}

/// Immutable consumers borrow dense inputs and validate lazy inputs before
/// expanding them into temporary storage.
pub fn read_operand(
    heap: &Heap,
    id: ValueId,
) -> Result<Option<crate::altrep::ObjectRead<'_>>, EvalError> {
    let Some(object) = heap.object(id) else {
        return Ok(None);
    };
    if let RObject::Altrep(provider) = object {
        check_materialization(heap, provider.as_ref())?;
    }
    crate::altrep::read_object(object)
        .map(Some)
        .ok_or(EvalError::TypeError("invalid ALTREP representation"))
}

/// Materialize an evaluated primitive operand when it is an ALTREP vector.
///
/// This is the conservative default boundary for primitives that have not
/// grown a provider-aware fast path yet: evaluation and promise forcing decide
/// the value, while representation expansion happens only when primitive data
/// access needs dense operands. Expansion is in place, so object identity,
/// attributes, and aliasing are preserved exactly as GNU's ALTREP dataptr
/// discipline arranges.
pub fn materialize_operand(heap: &mut Heap, value: ValueId) -> Result<ValueId, RSignal> {
    if let Some(RObject::Altrep(provider)) = heap.object(value) {
        check_materialization(heap, provider.as_ref())?;
        heap.materialize_altrep(value)
            .map_err(|_| RSignal::from(EvalError::TypeError("invalid ALTREP representation")))?;
    }
    Ok(value)
}

fn empty_argument(
    heap: &mut Heap,
    names: &SymbolInterner,
    args: ValueId,
    position: usize,
) -> RSignal {
    // GNU evaluates a strict .Internal argument list with the outer
    // invocation as its error call. Synthetic operands must not borrow it.
    let call = heap.eval.primitive_call;
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(call)
        && matches!(heap.object(*car),Some(RObject::Symbol {name,..}) if names.symbol_name(*name) == ".Internal")
        && let Some((inner, _, _)) = pairlist_parts(heap, *cdr)
        && matches!(heap.object(inner),Some(RObject::Language {cdr,..}) if *cdr == args)
    {
        crate::eval::set_error_call(heap, names, call);
    }
    EvalError::Condition(format!("argument {position} is empty")).into()
}

/// Evaluate and force the leading `expected` arguments of a call.
pub fn eval_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    expected: usize,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    while operands.len() < expected {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        // Empty actual arguments error with their 1-based call position
        // exactly as GNU's argument forcing reports them.
        if car == ValueId::MISSING {
            return Err(empty_argument(heap, interner, args, operands.len() + 1));
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        operands.push(materialize_operand(heap, forced)?);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if operands.len() != expected {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    Ok(operands)
}

/// Evaluate and force the leading `expected` arguments exactly as
/// [`eval_args`] arranges, rooting each operand into the frame the moment
/// it is produced. The plain helper accumulates operands in a Rust vector
/// across successive argument evaluations; inside an opaque primitive
/// extent that is correct because the veto holds collection off entirely,
/// but evaluator-transparent forms collect mid-extent — while the second
/// argument's expression evaluates, the first operand would otherwise sit
/// in the Rust vector alone, uninspectable to the tracer exactly as the
/// veto documentation warns. The evaluation semantics themselves are identical,
/// frame protection aside.
pub fn eval_args_rooted(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    expected: usize,
    frame: &crate::roots::RootFrame,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    while operands.len() < expected {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        if car == ValueId::MISSING {
            return Err(empty_argument(heap, interner, args, operands.len() + 1));
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        frame.protect(forced);
        let forced = materialize_operand(heap, forced)?;
        operands.push(forced);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if operands.len() != expected {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    Ok(operands)
}

/// Lenient positional collection exactly as the registry's
/// `eval_args_up_to` arranges — up to `max` arguments in call order,
/// named or not, stopping quietly at a missing actual — with the same
/// immediate-rooting discipline [`eval_args_rooted`] provides. Eval's
/// expression operand can be an unreferenced quote result while the
/// environment operands evaluate behind it, so the operand window must
/// be rooted one result at a time inside evaluator-transparent forms.
pub fn eval_args_up_to_rooted(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    max: usize,
    frame: &crate::roots::RootFrame,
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
        let forced = force_if_promise(heap, interner, evaluated)?;
        frame.protect(forced);
        let forced = materialize_operand(heap, forced)?;
        operands.push(forced);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(operands)
}

pub fn vector_length(heap: &Heap, value: ValueId) -> Option<usize> {
    let object = heap.object(value)?;
    if let Some(len) = crate::altrep::vector_len(object) {
        return Some(len);
    }
    match object {
        // GNU: length of a call counts the operator plus every argument
        // exactly as the pairlist chain encodes.
        RObject::Language { cdr, .. } => {
            let mut count = 1usize;
            let mut cursor = *cdr;
            let mut cycle = CycleGuard::new(cursor);
            while cursor != ValueId::NIL {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr, .. }) => {
                        count += 1;
                        cursor = *cdr;
                        if cursor == ValueId::NIL {
                            break;
                        }
                        if let Some(unique_len) =
                            cycle.advance(cursor, |id| match heap.object(id) {
                                Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
                                _ => None,
                            })
                        {
                            count = 1 + unique_len;
                            break;
                        }
                    }
                    _ => break,
                }
            }
            Some(count)
        }
        _ => None,
    }
}

/// Numeric coercion for the reduction and math primitives: logical and
/// integer vectors widen to reals with the NA bit pattern preserved.
pub fn reals_of_value(heap: &Heap, value: ValueId) -> Result<Vec<f64>, EvalError> {
    let object = heap
        .object(value)
        .ok_or(EvalError::TypeError("numeric argument expected"))?;
    crate::altrep::numeric_elements_as_real(object)
        .ok_or(EvalError::TypeError("numeric argument expected"))
}

/// Copy an object with one attribute replaced (or prepended when absent).
/// R's copy-on-write discipline: the original object is never mutated —
/// assignment binds the fresh copy, so aliases keep the old attributes.
/// The attribute chain itself is rebuilt node-by-node for the same reason.
pub fn copy_with_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    attr_name: &str,
    attr_value: ValueId,
) -> Result<ValueId, EvalError> {
    // GNU's NULL attribute behavior exactly — clearing an attribute on
    // NULL is a no-op while setting one refuses, no chain ever existing
    // for the null object itself.
    if obj == ValueId::NIL {
        return if attr_value == ValueId::NIL {
            Ok(ValueId::NIL)
        } else {
            Err(EvalError::Condition(
                "attempt to set an attribute on NULL".to_string(),
            ))
        };
    }
    if matches!(heap.object(obj), Some(RObject::Symbol { .. })) {
        if attr_value == ValueId::NIL {
            return Ok(obj);
        }
        return Err(EvalError::TypeError(
            "cannot set an attribute on a 'symbol'",
        ));
    }
    if attr_value != ValueId::NIL
        && let Some(RObject::Primitive(id)) = heap.object(obj)
    {
        return Err(EvalError::TypeError(if id.is_special() {
            "cannot set an attribute on a 'special'"
        } else {
            "cannot set an attribute on a 'builtin'"
        }));
    }
    let slot = heap
        .get(obj)
        .ok_or(EvalError::TypeError("attribute target missing"))?;
    let s4 = slot.flags.s4();
    let original_chain = slot.attrib;
    if !heap.is_live(attr_value) {
        return Err(EvalError::TypeError("attribute value missing"));
    }
    // Environment attributes change by reference. Keep the frame shared
    // instead of cloning all bindings and immediately discarding the copy.
    let body = match &slot.body {
        RObject::Environment { .. } => None,
        body => Some(body.clone()),
    };
    let chain = replace_attribute_chain(heap, interner, original_chain, attr_name, attr_value)?;
    let copy = body.map_or(obj, |body| heap.alloc(body));
    if let Some(slot) = heap.get_mut(copy) {
        slot.flags.set_s4(s4);
        slot.attrib = chain;
    }
    Ok(copy)
}

// Build the detached chain in insertion order. A replacement can share
// its existing symbol, but every pairlist cell must belong to the copy.
// Holding only the tail avoids a scratch Vec even on long attribute chains.
fn replace_attribute_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut cursor: ValueId,
    key: &str,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    let mut head = ValueId::NIL;
    let mut tail = ValueId::NIL;
    let mut found = false;
    let mut remaining = heap.live_object_count();
    loop {
        let (tag, car) = if cursor == ValueId::NIL {
            if found || value == ValueId::NIL {
                break;
            }
            let tag = heap.alloc(RObject::Symbol {
                name: interner.intern_symbol(key),
                value: ValueId::UNBOUND,
                internal: ValueId::UNBOUND,
            });
            found = true;
            (tag, value)
        } else {
            let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
                return Err(EvalError::TypeError("invalid attribute chain"));
            };
            let Some(RObject::Symbol { name, .. }) = heap.object(tag) else {
                return Err(EvalError::TypeError("invalid attribute tag"));
            };
            if remaining == 0 || !heap.is_live(car) {
                return Err(EvalError::TypeError("invalid attribute chain"));
            }
            remaining -= 1;
            cursor = cdr;
            if interner.symbol_name(*name) == key {
                found = true;
                if value == ValueId::NIL {
                    continue;
                }
                (tag, value)
            } else {
                (tag, car)
            }
        };
        let node = heap.alloc(RObject::Pairlist {
            car,
            cdr: ValueId::NIL,
            tag,
        });
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(tail) {
            *cdr = node;
        } else {
            head = node;
        }
        tail = node;
    }
    Ok(head)
}

/// `x$name` — exact-match extraction by name. The second operand is a
/// literal symbol, never evaluated — GNU's argument discipline for `$`.
/// The slice implements exact matching only; GNU's partial matching is
/// documented as future work. Atomic vectors extract a length-one vector
/// of the same type; list elements unbox exactly as `[[`.
/// Convert an evaluated argument into the cascade's value shape —
/// GNU's elementwise coercion exactly, strings passing through for
/// the character-valued parameters.
pub fn parvalue_of(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<crate::graphics::layout::ParValue> {
    use crate::graphics::layout::ParValue;
    let object = heap.object(value)?;
    let object = crate::altrep::read_object(object)?;
    match object.as_object() {
        RObject::Real(values) => Some(ParValue::Real(values.clone())),
        RObject::Integer(values) => Some(ParValue::Integer(values.clone())),
        RObject::Logical(values) => Some(ParValue::Logical(values.clone())),
        RObject::String(values) if values.len() == 1 => Some(ParValue::String(
            interner.string_text(values[0]).to_string(),
        )),
        _ => None,
    }
}

/// First element of a numeric vector as a double — the scalar extraction
/// the constructors share.
pub fn first_real(heap: &Heap, value: ValueId) -> Result<f64, EvalError> {
    match heap.object(value) {
        Some(RObject::Real(v)) if !v.is_empty() => Ok(v[0]),
        Some(RObject::Integer(v)) if !v.is_empty() => {
            if v[0] == crate::object::NA_INTEGER {
                Err(EvalError::TypeError("NA scalar"))
            } else {
                Ok(v[0] as f64)
            }
        }
        Some(RObject::Logical(v)) if !v.is_empty() => Ok(v[0] as f64),
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            AltrepLogicalType::Real => provider
                .elt_real(0)
                .ok_or(EvalError::TypeError("numeric scalar required")),
            AltrepLogicalType::Integer => match provider.elt_int(0) {
                Some(crate::object::NA_INTEGER) => Err(EvalError::TypeError("NA scalar")),
                Some(value) => Ok(value as f64),
                None => Err(EvalError::TypeError("numeric scalar required")),
            },
            AltrepLogicalType::Logical => provider
                .elt_int(0)
                .map(|value| value as f64)
                .ok_or(EvalError::TypeError("numeric scalar required")),
            AltrepLogicalType::Unknown => Err(EvalError::TypeError("numeric scalar required")),
        },
        _ => Err(EvalError::TypeError("numeric scalar required")),
    }
}

/// Extract the first string of an operand — the path coercion every file
/// primitive shares.
pub fn string_operand(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    match heap.object(value) {
        Some(RObject::String(values)) if !values.is_empty() => {
            Some(interner.string_text(values[0]).to_string())
        }
        _ => None,
    }
}

/// GNU primitive argument matching exactly as pmatch's exact pass:
/// tagged arguments bind by exact name first, untagged arguments fill
/// the remaining slots in order. Tags read through the interner as
/// plain symbol names.
pub fn eval_matched_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    names: &[&str],
) -> Result<Vec<Option<ValueId>>, RSignal> {
    eval_matched_args_indexed(heap, interner, args, caller_env, names)
        .map(|(slots, _indices)| slots)
}

/// The matched-formals pair [`eval_matched_args_indexed`] returns:
/// each formal slot's value alongside the index of the supplied argument
/// cell that filled it, in original call order.
pub type MatchedArgsIndexed = (Vec<Option<ValueId>>, Vec<Option<usize>>);

/// [`eval_matched_args`] plus the provenance metadata GNU's matchArgs
/// implies: alongside each formal slot value, the index of the supplied
/// argument cell that filled it (in original call order). Primitives
/// whose GNU reference re-arranges the matched slots for group dispatch
/// — round/signif in do_Math2 — need the cell provenance to rebuild the
/// arguments in formal order without re-evaluating anything.
pub fn eval_matched_args_indexed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    names: &[&str],
) -> Result<MatchedArgsIndexed, RSignal> {
    let mut slots: Vec<Option<ValueId>> = vec![None; names.len()];
    let mut indices: Vec<Option<usize>> = vec![None; names.len()];
    // Collect (tag, value) pairs without evaluating — matching is
    // structural exactly as GNU's argument resolution precedes forcing.
    let mut items: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = if tag == ValueId::NIL {
            None
        } else if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            Some(interner.symbol_name(*name).to_string())
        } else {
            None
        };
        items.push((name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Exact-name pass first.
    let mut used = vec![false; items.len()];
    for (slot, param) in names.iter().enumerate() {
        for (i, (tag, car)) in items.iter().enumerate() {
            if used[i] {
                continue;
            }
            if tag.as_deref() == Some(param) {
                let value = eval(heap, interner, *car, caller_env)?;
                let forced = force_if_promise(heap, interner, value)?;
                slots[slot] = Some(materialize_operand(heap, forced)?);
                indices[slot] = Some(i);
                used[i] = true;
                break;
            }
        }
    }
    // GNU's partial matching exactly as matchArgs arranges: a remaining
    // tagged argument binds the unique formal it prefixes; ambiguous or
    // absent prefixes leave the argument untouched.
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] {
            continue;
        }
        let Some(prefix) = tag.as_deref() else {
            continue;
        };
        if prefix.is_empty() {
            continue;
        }
        let candidates: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(slot, formal)| slots[*slot].is_none() && formal.starts_with(prefix))
            .map(|(slot, _)| slot)
            .collect();
        if candidates.len() == 1 {
            let slot = candidates[0];
            heap.warn_partial_argument(
                interner,
                prefix,
                names[slot],
                caller_env,
                heap.eval.primitive_call,
            )?;
            let value = eval(heap, interner, *car, caller_env)?;
            let forced = force_if_promise(heap, interner, value)?;
            slots[slot] = Some(materialize_operand(heap, forced)?);
            indices[slot] = Some(i);
            used[i] = true;
        }
    }
    // Positional filling for the untagged remainder.
    let mut next_slot = 0;
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] || tag.is_some() {
            continue;
        }
        while next_slot < names.len() && slots[next_slot].is_some() {
            next_slot += 1;
        }
        if next_slot >= names.len() {
            break;
        }
        let value = eval(heap, interner, *car, caller_env)?;
        let forced = force_if_promise(heap, interner, value)?;
        slots[next_slot] = Some(materialize_operand(heap, forced)?);
        indices[next_slot] = Some(i);
        used[i] = true;
    }
    // GNU's unmatched-argument errors exactly as matchArgs arranges: a
    // leftover tag naming a formal exactly is the multiple-match error;
    // anything else left over is the unused-argument error with the
    // expressions deparsed into the message.
    let unused: Vec<usize> = (0..items.len()).filter(|i| !used[*i]).collect();
    if !unused.is_empty() {
        for &i in &unused {
            if let Some(tag) = items[i].0.as_deref()
                && names.contains(&tag)
            {
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    tag
                ))));
            }
        }
        let parts: Vec<String> = unused
            .iter()
            .map(|&i| {
                let expr = crate::print::deparse(heap, interner, items[i].1);
                match items[i].0.as_deref() {
                    Some(tag) => format!("{} = {}", tag, expr),
                    None => expr,
                }
            })
            .collect();
        let label = if parts.len() == 1 {
            "unused argument"
        } else {
            "unused arguments"
        };
        let joined = if parts.len() == 1 {
            parts[0].clone()
        } else {
            format!("({})", parts.join(", "))
        };
        let message = if parts.len() == 1 {
            format!("{} ({})", label, joined)
        } else {
            format!("{} {}", label, joined)
        };
        return Err(RSignal::Error(EvalError::Condition(message)));
    }
    Ok((slots, indices))
}

/// Match before evaluating, then force each supplied argument once in
/// formal order. Keep earlier values live through later callbacks and GC.
pub fn eval_matched_args_rooted(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    names: &[&str],
    frame: &crate::roots::RootFrame,
) -> Result<Vec<Option<ValueId>>, RSignal> {
    let mut slots = match_raw_args(heap, interner, args, names)?;
    for slot in slots.iter_mut().flatten() {
        let evaluated = eval(heap, interner, *slot, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        frame.protect(forced);
        *slot = materialize_operand(heap, forced)?;
    }
    Ok(slots)
}

/// Structural argument matching without evaluating argument expressions —
/// exact, partial, and positional passes plus unused/duplicate diagnostics
/// matching [`eval_matched_args_indexed`] for SPECIAL primitives such as
/// `on.exit` and `browser`.
pub fn match_raw_args(
    heap: &Heap,
    interner: &SymbolInterner,
    args: ValueId,
    names: &[&str],
) -> Result<Vec<Option<ValueId>>, RSignal> {
    // A trailing ... accepts unused actuals without evaluating them.
    // Only the fixed formals contribute slots to the result.
    let (names, dots) = match names.strip_suffix(&["..."]) {
        Some(fixed) => (fixed, true),
        None => (names, false),
    };
    let mut slots: Vec<Option<ValueId>> = vec![None; names.len()];
    let mut items: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = if tag == ValueId::NIL {
            None
        } else if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            Some(interner.symbol_name(*name).to_string())
        } else {
            None
        };
        items.push((name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut used = vec![false; items.len()];
    for (slot, param) in names.iter().enumerate() {
        for (i, (tag, car)) in items.iter().enumerate() {
            if used[i] {
                continue;
            }
            if tag.as_deref() == Some(param) {
                slots[slot] = Some(*car);
                used[i] = true;
                break;
            }
        }
    }
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] {
            continue;
        }
        let Some(prefix) = tag.as_deref() else {
            continue;
        };
        if prefix.is_empty() {
            continue;
        }
        let candidates: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(slot, formal)| slots[*slot].is_none() && formal.starts_with(prefix))
            .map(|(slot, _)| slot)
            .collect();
        if candidates.len() == 1 {
            slots[candidates[0]] = Some(*car);
            used[i] = true;
        }
    }
    let mut next_slot = 0;
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] || tag.is_some() {
            continue;
        }
        while next_slot < names.len() && slots[next_slot].is_some() {
            next_slot += 1;
        }
        if next_slot >= names.len() {
            break;
        }
        slots[next_slot] = Some(*car);
        used[i] = true;
    }
    let unused: Vec<usize> = (0..items.len()).filter(|i| !used[*i]).collect();
    if !unused.is_empty() {
        for &i in &unused {
            if let Some(tag) = items[i].0.as_deref()
                && names.contains(&tag)
            {
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    tag
                ))));
            }
        }
        if dots {
            return Ok(slots);
        }
        let parts: Vec<String> = unused
            .iter()
            .map(|&i| {
                let expr = crate::print::deparse(heap, interner, items[i].1);
                match items[i].0.as_deref() {
                    Some(tag) => format!("{} = {}", tag, expr),
                    None => expr,
                }
            })
            .collect();
        let label = if parts.len() == 1 {
            "unused argument"
        } else {
            "unused arguments"
        };
        let joined = if parts.len() == 1 {
            parts[0].clone()
        } else {
            format!("({})", parts.join(", "))
        };
        let message = if parts.len() == 1 {
            format!("{} ({})", label, joined)
        } else {
            format!("{} {}", label, joined)
        };
        return Err(RSignal::Error(EvalError::Condition(message)));
    }
    Ok(slots)
}

/// The eval_matched_args_dots payload — formal slots in signature order
/// plus the unconsumed dots as (tag, value) pairs in supplied order.
type MatchedArgsDots = (Vec<Option<ValueId>>, Vec<(Option<String>, ValueId)>);

/// GNU primitive argument matching for implementations whose R-level
/// signature ends in `...`: the exact, partial, and positional passes are
/// identical to eval_matched_args, but arguments no formal consumes are
/// evaluated once in supplied order and returned as the dots payload.
/// Evaluation order remains matching order — exact matches first in formal
/// order, then partial and positional matches, with dots forced last.
pub fn eval_matched_args_dots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    names: &[&str],
) -> Result<MatchedArgsDots, RSignal> {
    let mut slots: Vec<Option<ValueId>> = vec![None; names.len()];
    // Collect (tag, value) pairs without evaluating — matching is
    // structural exactly as GNU's argument resolution precedes forcing.
    let mut items: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = if tag == ValueId::NIL {
            None
        } else if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            Some(interner.symbol_name(*name).to_string())
        } else {
            None
        };
        items.push((name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Exact-name pass first.
    let mut used = vec![false; items.len()];
    for (slot, param) in names.iter().enumerate() {
        for (i, (tag, car)) in items.iter().enumerate() {
            if used[i] {
                continue;
            }
            if tag.as_deref() == Some(param) {
                let value = eval(heap, interner, *car, caller_env)?;
                let forced = force_if_promise(heap, interner, value)?;
                slots[slot] = Some(materialize_operand(heap, forced)?);
                used[i] = true;
                break;
            }
        }
    }
    // Partial matching exactly as the strict matcher: a remaining tagged
    // argument binds the unique open formal it prefixes; ambiguous or
    // absent prefixes remain for the dots payload.
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] {
            continue;
        }
        let Some(prefix) = tag.as_deref() else {
            continue;
        };
        if prefix.is_empty() {
            continue;
        }
        let candidates: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(slot, formal)| slots[*slot].is_none() && formal.starts_with(prefix))
            .map(|(slot, _)| slot)
            .collect();
        if candidates.len() == 1 {
            let slot = candidates[0];
            heap.warn_partial_argument(
                interner,
                prefix,
                names[slot],
                caller_env,
                heap.eval.primitive_call,
            )?;
            let value = eval(heap, interner, *car, caller_env)?;
            let forced = force_if_promise(heap, interner, value)?;
            slots[slot] = Some(materialize_operand(heap, forced)?);
            used[i] = true;
        }
    }
    // Positional filling for the untagged remainder.
    let mut next_slot = 0;
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] || tag.is_some() {
            continue;
        }
        while next_slot < names.len() && slots[next_slot].is_some() {
            next_slot += 1;
        }
        if next_slot >= names.len() {
            break;
        }
        let value = eval(heap, interner, *car, caller_env)?;
        let forced = force_if_promise(heap, interner, value)?;
        slots[next_slot] = Some(materialize_operand(heap, forced)?);
        used[i] = true;
    }
    // A second exact actual for a fixed formal is GNU's multiple-match
    // error even when `...` would otherwise absorb ordinary leftovers.
    for (i, (tag, _)) in items.iter().enumerate() {
        if used[i] {
            continue;
        }
        if let Some(tag) = tag.as_deref()
            && names.contains(&tag)
        {
            return Err(RSignal::Error(EvalError::Condition(format!(
                "formal argument \"{}\" matched by multiple actual arguments",
                tag
            ))));
        }
    }
    // Everything unconsumed is dots: evaluate each expression exactly
    // once, in supplied order, after every fixed-formal match has forced.
    let mut leftovers = Vec::new();
    for (i, (tag, car)) in items.iter().enumerate() {
        if used[i] {
            continue;
        }
        let value = eval(heap, interner, *car, caller_env)?;
        let forced = force_if_promise(heap, interner, value)?;
        let value = materialize_operand(heap, forced)?;
        leftovers.push((tag.clone(), value));
    }
    Ok((slots, leftovers))
}

/// Numeric payload of a vector as reals — integer input widens exactly.
pub fn numeric_vector(heap: &Heap, value: ValueId) -> Vec<f64> {
    heap.object(value)
        .and_then(crate::altrep::numeric_elements_as_real)
        .unwrap_or_default()
}

/// GNU's argument binding for fixed-formals primitives: named arguments
/// claim their exact formal slots first, unnamed arguments fill the open
/// slots in call order. Slots left open read as None.
pub fn bind_formals(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    formals: &[&str],
) -> Result<Vec<Option<ValueId>>, RSignal> {
    let mut slots: Vec<Option<ValueId>> = vec![None; formals.len()];
    let mut pending: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
            continue;
        }
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        pending.push((tag_name, materialize_operand(heap, forced)?));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Exact-name pass first — GNU's partial matching then claims unique-
    // prefix tags before positional fill, exactly as matchArgs arranges.
    let mut unmatched_tagged: Vec<(String, ValueId)> = Vec::new();
    let mut positional: Vec<ValueId> = Vec::new();
    for (tag, value) in pending {
        match tag
            .as_deref()
            .and_then(|n| formals.iter().position(|f| *f == n))
        {
            Some(slot) if slots[slot].is_none() => slots[slot] = Some(value),
            Some(_) => {}
            None => match tag {
                Some(name) if !name.is_empty() => unmatched_tagged.push((name, value)),
                _ => positional.push(value),
            },
        }
    }
    for (name, value) in unmatched_tagged {
        let candidates: Vec<usize> = formals
            .iter()
            .enumerate()
            .filter(|(slot, formal)| slots[*slot].is_none() && formal.starts_with(name.as_str()))
            .map(|(slot, _)| slot)
            .collect();
        if candidates.len() == 1 {
            slots[candidates[0]] = Some(value);
        }
    }
    let mut iter = positional.into_iter();
    for slot in slots.iter_mut() {
        if slot.is_none()
            && let Some(v) = iter.next()
        {
            *slot = Some(v);
        }
    }
    Ok(slots)
}

/// GNU asLogical uses only the first element, including for partial
/// matching flags and the na.rm argument of matrix reductions.
pub fn scalar_as_logical(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    if value == ValueId::MISSING {
        return crate::object::NA_INTEGER;
    }
    match heap.object(value) {
        Some(
            obj @ (RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Altrep(_)),
        ) => {
            if let Some(value) = crate::altrep::int_elt(obj, 0) {
                return value;
            }
            crate::altrep::real_elt(obj, 0)
                .map(|value| {
                    if value.is_nan() {
                        crate::object::NA_INTEGER
                    } else if value == 0.0 {
                        0
                    } else {
                        1
                    }
                })
                .unwrap_or(crate::object::NA_INTEGER)
        }
        Some(RObject::Complex(values)) => values
            .first()
            .map(|value| {
                if value.r.is_nan() || value.i.is_nan() {
                    crate::object::NA_INTEGER
                } else if value.r == 0.0 && value.i == 0.0 {
                    0
                } else {
                    1
                }
            })
            .unwrap_or(crate::object::NA_INTEGER),
        Some(RObject::Raw(values)) => values
            .first()
            .map(|value| if *value == 0 { 0 } else { 1 })
            .unwrap_or(crate::object::NA_INTEGER),
        Some(RObject::String(values)) => values
            .first()
            .map(|value| match interner.string_text(*value) {
                "TRUE" | "True" | "true" | "T" => 1,
                "FALSE" | "False" | "false" | "F" => 0,
                _ => crate::object::NA_INTEGER,
            })
            .unwrap_or(crate::object::NA_INTEGER),
        _ => crate::object::NA_INTEGER,
    }
}

pub fn logical_or_na(heap: &Heap, value: ValueId) -> Option<bool> {
    match heap.object(value) {
        Some(RObject::Logical(vals)) => {
            let first = vals.first().copied().unwrap_or(crate::object::NA_INTEGER);
            if first == crate::object::NA_INTEGER {
                None
            } else {
                Some(first != 0)
            }
        }
        Some(RObject::Altrep(provider))
            if matches!(provider.logical_type(), AltrepLogicalType::Logical) =>
        {
            let first = if provider.is_empty() {
                crate::object::NA_INTEGER
            } else {
                provider.elt_int(0).unwrap_or(crate::object::NA_INTEGER)
            };
            if first == crate::object::NA_INTEGER {
                None
            } else {
                Some(first != 0)
            }
        }
        _ => Some(false),
    }
}

/// First logical element as a boolean — the tagged-argument coercion every
/// flag-style parameter shares.
pub fn logical_scalar(heap: &Heap, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) != 0.0,
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            AltrepLogicalType::Logical | AltrepLogicalType::Integer => {
                provider.elt_int(0).unwrap_or(0) != 0
            }
            AltrepLogicalType::Real => provider.elt_real(0).unwrap_or(0.0) != 0.0,
            AltrepLogicalType::Unknown => false,
        },
        _ => false,
    }
}

/// Build a named list from (name, value) entries — GNU's list shape with
/// the names attribute exactly as introspection primitives report.
pub fn named_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: Vec<(&str, ValueId)>,
) -> EvalResult {
    let names: Vec<_> = entries
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let items: Vec<ValueId> = entries.iter().map(|(_, v)| *v).collect();
    let result = heap.alloc(RObject::List(items));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// Destructure a pairlist node's triple exactly as the cdr-walking idiom
/// needs — owned copies end the heap borrow at the read, so the loop body
/// may mutate freely.
pub fn pairlist_parts(
    heap: &Heap,
    value: crate::id::ValueId,
) -> Option<(crate::id::ValueId, crate::id::ValueId, crate::id::ValueId)> {
    match heap.object(value) {
        Some(crate::object::RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
        _ => None,
    }
}
/// The (car, cdr) half of the pairlist-walking idiom exactly as
/// pairlist_parts shapes the triple — owned copies end the borrow.
pub fn pairlist_car_cdr(
    heap: &Heap,
    value: crate::id::ValueId,
) -> Option<(crate::id::ValueId, crate::id::ValueId)> {
    match heap.object(value) {
        Some(crate::object::RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::altrep::CompactSeq;
    use crate::object::AltrepProvider;
    use std::rc::Rc;

    #[test]
    fn replacing_an_attribute_shares_only_the_symbol_and_preserves_aliases() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let base = heap.alloc(RObject::Integer(vec![1]));
        let a = heap.alloc(RObject::String(vec![interner.intern_string("a")]));
        let b = heap.alloc(RObject::String(vec![interner.intern_string("b")]));
        let old = copy_with_attrib(&mut heap, &mut interner, base, "names", a).unwrap();
        let original = heap.get(old).unwrap().attrib;
        let (_, _, tag) = pairlist_parts(&heap, original).unwrap();
        let before = heap.live_object_count();
        let new = copy_with_attrib(&mut heap, &mut interner, old, "names", b).unwrap();
        assert_eq!(heap.live_object_count() - before, 2);
        let changed = heap.get(new).unwrap().attrib;
        assert_ne!(original, changed);
        assert_eq!(
            pairlist_parts(&heap, original),
            Some((a, ValueId::NIL, tag))
        );
        assert_eq!(pairlist_parts(&heap, changed), Some((b, ValueId::NIL, tag)));
        let stale = ValueId::new(b.slot_index().unwrap() as u32, b.generation() + 1);
        assert!(copy_with_attrib(&mut heap, &mut interner, new, "names", stale).is_err());
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(original) else {
            panic!()
        };
        *cdr = original;
        assert!(copy_with_attrib(&mut heap, &mut interner, old, "names", b).is_err());
        assert_eq!(pairlist_parts(&heap, changed), Some((b, ValueId::NIL, tag)));
    }

    fn compact_operand(heap: &mut Heap, first: i32, last: i32) -> ValueId {
        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(first, last).expect("valid test sequence"));
        heap.alloc(RObject::Altrep(provider))
    }

    #[test]
    fn eval_args_materializes_compact_altrep_operands_in_place() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let operand = compact_operand(&mut heap, 1, 3);
        let args = heap.alloc(RObject::Pairlist {
            car: operand,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });

        let operands = eval_args(&mut heap, &mut interner, args, ValueId::NIL, 1)
            .expect("compact operand evaluates and forces");

        assert_eq!(operands, vec![operand]);
        assert!(
            matches!(heap.object(operand), Some(RObject::Integer(values)) if values == &[1, 2, 3]),
            "the standard primitive operand path expands the representation in place"
        );
    }

    #[test]
    fn eval_args_accepts_nil_operands_without_altrep_expansion() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let args = heap.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });

        let operands = eval_args(&mut heap, &mut interner, args, ValueId::NIL, 1)
            .expect("NIL is an ordinary self-evaluating operand");

        assert_eq!(operands, vec![ValueId::NIL]);
    }

    #[test]
    fn vector_length_and_numeric_reads_use_provider_fast_paths_without_expansion() {
        let mut heap = Heap::new();
        let operand = compact_operand(&mut heap, 4, 6);

        assert_eq!(vector_length(&heap, operand), Some(3));
        assert_eq!(reals_of_value(&heap, operand), Ok(vec![4.0, 5.0, 6.0]));
        assert_eq!(numeric_vector(&heap, operand), vec![4.0, 5.0, 6.0]);
        assert_eq!(first_real(&heap, operand), Ok(4.0));
        assert!(
            matches!(heap.object(operand), Some(RObject::Altrep(_))),
            "read-only fast paths must not mutate the heap representation"
        );
    }
}
