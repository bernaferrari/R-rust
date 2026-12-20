//! Object `names`, `names<-`, `setNames`, and pairlist tag installation.

use super::super::*;
use super::class::data_class;

/// `names(x)` — the names attribute as a character vector, or NIL when the
/// object has none, exactly GNU.
pub fn names_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU's internal genericity exactly as do_names arranges: a classed
    // object dispatches `names.<class>` when the method resolves — the
    // POSIXlt reading its time-point names through the year
    // component rather than the component-name attribute — unclassed
    // objects and methodless classes falling through to the attribute.
    // The strict argument evaluates once before the probe exactly as GNU's
    // single evaluation arranges.
    if let Some(result) =
        try_method_dispatch_evaluated(heap, interner, "names", args, &operands, caller_env)?
    {
        return Ok(result);
    }
    if operands[0] == ValueId::EMPTY_ENV
        || matches!(heap.object(operands[0]), Some(RObject::Environment { .. }))
    {
        let names = if let Some(RObject::Environment { frame, .. }) = heap.object(operands[0]) {
            match frame {
                r_core::object::EnvFrame::Hash(map) => map
                    .gnu_entries(interner)
                    .into_iter()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .map(|(symbol, _)| interner.symbol_print_name(symbol))
                    .collect(),
                ordered => ordered
                    .ordered_bindings()
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .map(|(symbol, _)| interner.symbol_print_name(*symbol))
                    .collect(),
            }
        } else {
            Vec::new()
        };
        return Ok(heap.alloc(RObject::String(names)));
    }
    raw_names(heap, interner, operands[0])
}

fn one_dimensional(heap: &Heap, interner: &mut SymbolInterner, obj: ValueId) -> bool {
    get_attrib(heap, interner, obj, "dim").is_some_and(
        |dim| matches!(heap.object(dim), Some(RObject::Integer(dims)) if dims.len() == 1),
    )
}

pub(in crate::primitives) fn raw_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
) -> EvalResult {
    if one_dimensional(heap, interner, obj)
        && let Some(dn) = get_attrib(heap, interner, obj, "dimnames")
        && let Some(RObject::List(items)) = heap.object(dn)
        && let Some(&first) = items.first()
    {
        return Ok(first);
    }
    if matches!(
        heap.object(obj),
        Some(RObject::Language { .. } | RObject::Pairlist { .. })
    ) {
        let mut cursor = obj;
        let len = names_target_length(heap, obj)?;
        let (mut labels, reservation) = super::super::coercion::label_buffer(heap, len)?;
        let empty = interner.intern_string("");
        for _ in 0..len {
            let Some(RObject::Language { tag, cdr, .. } | RObject::Pairlist { tag, cdr, .. }) =
                heap.object(cursor)
            else {
                break;
            };
            let label = match heap.object(*tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_print_name(*name),
                _ => empty,
            };
            labels.push(label);
            cursor = *cdr;
        }
        drop(reservation);
        return Ok(if labels.iter().all(|&v| v == empty) {
            ValueId::NIL
        } else {
            heap.alloc(RObject::String(labels))
        });
    }
    Ok(get_attrib(heap, interner, obj, "names").unwrap_or(ValueId::NIL))
}

pub(in crate::primitives) fn names_target_length(
    heap: &Heap,
    obj: ValueId,
) -> Result<usize, EvalError> {
    if let Some(length) = heap.object(obj).and_then(r_core::altrep::vector_len) {
        return Ok(length);
    }
    if matches!(heap.object(obj), Some(RObject::S4Object)) {
        return Ok(1);
    }
    if obj == ValueId::NIL {
        return Err(EvalError::TypeError("attempt to set an attribute on NULL"));
    }
    if !matches!(
        heap.object(obj),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        return Err(EvalError::TypeError("names() applied to a non-vector"));
    }
    // No acyclic spine can visit more live objects than the arena owns.
    let mut cursor = obj;
    for count in 0..=heap.live_object_count() {
        match heap.object(cursor) {
            Some(RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. }) => cursor = *cdr,
            _ => return Ok(count),
        }
    }
    Err(EvalError::TypeError("cyclic names target"))
}

fn names_length_error(given: usize, target: usize) -> EvalError {
    EvalError::Condition(format!(
        "'names' attribute [{given}] must be the same length as the vector [{target}]"
    ))
}

fn pad_or_check_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target_len: usize,
) -> Result<ValueId, EvalError> {
    if value == ValueId::NIL {
        return Ok(value);
    }
    let given = vector_length(heap, value).unwrap_or(0);
    if given > target_len {
        return Err(names_length_error(given, target_len));
    }
    if given == target_len {
        return Ok(value);
    }
    heap.check_allocation(target_len, 8)?;
    let mut entries: Vec<r_core::intern::InternedStr> = match heap.object(value) {
        Some(RObject::String(values)) => values.clone(),
        _ => Vec::new(),
    };
    let na = interner.intern_string("\0NA");
    entries.resize(target_len, na);
    let labels = raw_names(heap, interner, value).map_err(names_error)?;
    let padded = heap.alloc(RObject::String(entries));
    // length<- preserves only the labels of a named vector. New values
    // are NA while the labels for those values are empty strings.
    if let Some(RObject::String(labels)) = heap.object(labels) {
        // Both the labels and the copy carrying them are allocated below.
        heap.check_allocation(target_len, 16)?;
        let mut labels = labels.clone();
        labels.resize(target_len, interner.intern_string(""));
        let labels = heap.alloc(RObject::String(labels));
        return copy_with_attrib(heap, interner, padded, "names", labels);
    }
    Ok(padded)
}

fn names_error(signal: RSignal) -> EvalError {
    match signal {
        RSignal::Error(error) => *error,
        _ => EvalError::TypeError("invalid names"),
    }
}

fn materialize_names_operand(heap: &mut Heap, value: ValueId) -> Result<(), EvalError> {
    r_core::prim::materialize_operand(heap, value)
        .map(|_| ())
        .map_err(names_error)
}

fn attribute_names_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    materialize_names_operand(heap, value)?;
    if !matches!(heap.object(value), Some(RObject::String(_))) {
        heap.check_allocation(vector_length(heap, value).unwrap_or(1), 8)?;
    }
    // namesgets coerces the underlying storage, bypassing class methods.
    // Atomic conversion carries the attribute chain onto a fresh vector.
    let attrs = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
    match heap.object(value) {
        Some(RObject::String(_)) => Ok(value),
        Some(RObject::List(_) | RObject::Expression(_)) => {
            let converted = super::super::coercion::coerce_character_storage(heap, interner, value)
                .map_err(names_error)?;
            if let Some(labels) = get_attrib(heap, interner, value, "names") {
                return copy_with_attrib(heap, interner, converted, "names", labels);
            }
            Ok(converted)
        }
        Some(object) if r_core::altrep::vector_len(object).is_some() => {
            let converted = super::super::coercion::coerce_character_storage(heap, interner, value)
                .map_err(names_error)?;
            if let Some(slot) = heap.get_mut(converted) {
                slot.attrib = attrs;
            }
            Ok(converted)
        }
        _ => coerce_character(heap, interner, value).map_err(names_error),
    }
}

/// GNU's attr(x, "names") <- pairlist path: pairlist cells are coerced
/// one at a time and excess cells are truncated by the target-sized
/// output buffer exactly as namesgets arranges.
fn attr_pairlist_names_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target_len: usize,
) -> Result<ValueId, EvalError> {
    // GNU validates the entire pairlist before truncating. A zero-length
    // vector is valid here but fails if its string is actually requested.
    let mut cursor = value;
    let mut remaining = heap.live_object_count();
    while cursor != ValueId::NIL {
        let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) else {
            return Err(EvalError::TypeError("incompatible 'names' argument"));
        };
        if remaining == 0
            || !matches!(
                heap.object(*car).and_then(r_core::altrep::vector_len),
                Some(0 | 1)
            )
        {
            return Err(EvalError::TypeError("incompatible 'names' argument"));
        }
        remaining -= 1;
        cursor = *cdr;
    }
    // Keep the result admitted during every deferred read. Unvisited
    // trailing cells use R's blank string, not names<-'s NA padding.
    let (mut out, reservation) = super::super::coercion::label_buffer(heap, target_len)?;
    cursor = value;
    while out.len() < target_len && cursor != ValueId::NIL {
        let Some((cell, next, _)) = pairlist_parts(heap, cursor) else {
            return Err(EvalError::TypeError("incompatible 'names' argument"));
        };
        cursor = next;
        // Read only the retained cell, at its turn. Expanding a provider
        // in place would freeze its value for aliases and subsequent
        // assignments. Detach the handle before calling provider code.
        let cell = if let Some(RObject::Altrep(provider)) = heap.object(cell) {
            let provider = std::rc::Rc::clone(provider);
            let len = provider.len();
            if len > 1 {
                return Err(EvalError::TypeError("incompatible 'names' argument"));
            }
            // One dense scalar (at most one double) and its character slot.
            heap.check_allocation(len, 16)?;
            let body = r_core::altrep::validated_materialization(provider.as_ref())
                .filter(|body| r_core::altrep::vector_len(body) == Some(len))
                .ok_or(EvalError::TypeError("invalid ALTREP representation"))?;
            heap.alloc(body)
        } else {
            cell
        };
        let coerced = attribute_names_character(heap, interner, cell)?;
        let first = match heap.object(coerced) {
            Some(RObject::String(values)) => values.first().copied(),
            _ => None,
        };
        let Some(first) = first else {
            return Err(EvalError::Condition(
                "Value of SET_STRING_ELT() must be a 'CHARSXP' not a 'NULL'".to_string(),
            ));
        };
        out.push(first);
    }
    out.resize(target_len, interner.intern_string(""));
    drop(reservation);
    Ok(heap.alloc(RObject::String(out)))
}

fn normalize_names_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
    via_attribute: bool,
) -> Result<ValueId, EvalError> {
    if value == ValueId::NIL {
        return Ok(value);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(obj);
    roots.protect(value);
    materialize_names_operand(heap, value)?;
    let target_len = names_target_length(heap, obj)?;
    let value = match heap.object(value) {
        Some(RObject::Pairlist { .. }) if via_attribute => {
            attr_pairlist_names_value(heap, interner, value, target_len)?
        }
        // names<- uses as.character, which drops attributes on the labels.
        // attr(x, "names") <- value retains them. Never change the RHS alias.
        Some(RObject::String(labels))
            if !via_attribute
                && heap
                    .get(value)
                    .is_some_and(|slot| slot.attrib != ValueId::NIL) =>
        {
            heap.check_allocation(labels.len(), 8)?;
            heap.alloc(RObject::String(labels.clone()))
        }
        Some(RObject::String(_)) => value,
        Some(RObject::Closure { .. }) => {
            return Err(EvalError::TypeError(
                "cannot coerce type 'closure' to vector of type 'character'",
            ));
        }
        Some(RObject::Environment { .. }) => {
            return Err(EvalError::TypeError(if via_attribute {
                "environments cannot be coerced to other types"
            } else {
                "cannot coerce type 'environment' to vector of type 'character'"
            }));
        }
        _ if via_attribute => attribute_names_character(heap, interner, value)?,
        _ => coerce_character(heap, interner, value).map_err(names_error)?,
    };
    roots.protect(value);
    // checkNames leaves non-vector S4 validation to methods. The
    // pairlist resize and short-vector padding still happen first.
    if matches!(heap.object(obj), Some(RObject::S4Object))
        && vector_length(heap, value).is_some_and(|len| len >= target_len)
    {
        return Ok(value);
    }
    pad_or_check_names(heap, interner, value, target_len)
}

/// The names<- core, shared between the replacement primitive and the
/// assignment desugar: a copy of the object carrying the new names.
pub fn names_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    let value = normalize_names_value(heap, interner, obj, value, false)?;
    let env = heap.packages.global_env_id.unwrap_or(ValueId::EMPTY_ENV);
    install_names(heap, interner, obj, value, env).map_err(names_error)
}

fn install_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let target_bytes = heap.object(obj).map_or(0, r_core::heap::payload_estimate);
    heap.check_allocation(target_bytes, 1)?;
    if one_dimensional(heap, interner, obj) {
        let labels = if value == ValueId::NIL {
            value
        } else {
            let axis = if vector_length(heap, value) == Some(0) {
                ValueId::NIL
            } else if is_factor(heap, interner, value) {
                return Err(EvalError::TypeError("malformed factor").into());
            } else {
                value
            };
            heap.check_allocation(target_bytes.saturating_add(8), 1)?;
            heap.alloc(RObject::List(vec![axis]))
        };
        let roots = heap.eval.eval_roots.frame();
        roots.protect(labels);
        let obj = if value != ValueId::NIL
            && matches!(heap.object(obj), Some(RObject::Pairlist { .. }))
        {
            tagged_copy(heap, interner, obj, value, true, caller_env)?
        } else {
            obj
        };
        return copy_with_attrib(heap, interner, obj, "dimnames", labels).map_err(RSignal::from);
    }
    if !matches!(
        heap.object(obj),
        Some(RObject::Language { .. } | RObject::Pairlist { .. })
    ) {
        return copy_with_attrib(heap, interner, obj, "names", value).map_err(RSignal::from);
    }
    tagged_copy(heap, interner, obj, value, false, caller_env)
}

/// GNU installTrChar compares native spellings and limits the translated
/// name to MAXIDSIZE bytes. Do not allocate a copy of oversized input.
pub(in crate::primitives) fn install_tag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: r_core::InternedStr,
    caller_env: ValueId,
) -> Result<r_core::SymId, RSignal> {
    use r_core::intern::EncMark;
    use r_core::locale::{NativeEncoding, visit_native_bytes};
    const LIMIT: usize = 10_000;
    const TOO_LONG: EvalError = EvalError::TypeError("variable names are limited to 10000 bytes");
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    let native = heap.io.native_encoding;
    if mark == EncMark::Unknown
        || (mark == EncMark::Utf8 && native == NativeEncoding::Utf8)
        || (mark == EncMark::Latin1 && native == NativeEncoding::Latin1)
    {
        if bytes.len() > LIMIT {
            return Err(TOO_LONG.into());
        }
        return Ok(interner.intern_native_symbol(id));
    }
    let mut len = 0usize;
    let mut substituted = false;
    visit_native_bytes(bytes, mark, native, |part| {
        len = len.saturating_add(part.len());
        substituted |= part.len() > 1 && part[0] == b'<';
        len <= LIMIT
    })
    .map_err(EvalError::TypeError)?;
    if len > LIMIT {
        return Err(TOO_LONG.into());
    }
    let _workspace = heap.reserve_diagnostic(len)?;
    let mut text = Vec::new();
    text.try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    visit_native_bytes(bytes, mark, native, |part| {
        text.extend_from_slice(part);
        true
    })
    .map_err(EvalError::TypeError)?;
    if substituted {
        let _diagnostic = heap.reserve_diagnostic(len.saturating_mul(3).saturating_add(64))?;
        let warning = format!(
            "unable to translate '{}' to native encoding",
            String::from_utf8_lossy(&text)
        );
        // applydefine exposes the source assignment to handlers, never
        // its synthetic setter. An explicit setter uses the caller's frame.
        let call = heap
            .eval
            .replacement_call
            .filter(|&(setter, _)| setter == heap.eval.primitive_call)
            .map_or(ValueId::NIL, |(_, assignment)| assignment);
        signal_warning_with_call(heap, interner, &warning, caller_env, call)?;
    }
    let name = interner.intern_bytes_marked_checked(heap, &text, EncMark::Unknown, 0)?;
    Ok(interner.intern_native_symbol(name))
}

pub(super) fn tagged_copy(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
    dimension: bool,
    caller_env: ValueId,
) -> EvalResult {
    // Translation warnings can run R handlers and collect between tags.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(obj);
    roots.protect(value);
    roots.protect(caller_env);
    // Tags belong to the cons cells. Rebuild the spine so aliases retain
    // their original tags, including the operator tag on a call.
    let mut cursor = obj;
    let count = names_target_length(heap, obj)?;
    type Cell = (ValueId, Option<r_core::SymId>);
    let bytes = count
        .checked_mul(size_of::<Cell>())
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    let _workspace = heap.reserve_diagnostic(bytes)?;
    let mut cells = Vec::<Cell>::new();
    cells
        .try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    // Validate and translate in source order before constructing the copy.
    for index in 0..count {
        let Some(&RObject::Language { cdr, .. } | &RObject::Pairlist { cdr, .. }) =
            heap.object(cursor)
        else {
            return Err(EvalError::TypeError("invalid names target").into());
        };
        let label = match heap.object(value) {
            Some(RObject::String(labels)) => labels.get(index).copied(),
            _ => None,
        };
        // dimnamesgets installs every label, including NA, as a symbol.
        // namesgets instead removes tags for NA and the empty string.
        let name = match label {
            None => None,
            Some(id) if interner.string_bytes(id) == b"\0NA" => {
                dimension.then(|| interner.intern_symbol("NA"))
            }
            Some(id) if interner.string_bytes(id).is_empty() => {
                if dimension {
                    return Err(
                        EvalError::TypeError("attempt to use zero-length variable name").into(),
                    );
                }
                None
            }
            Some(id) => Some(install_tag(heap, interner, id, caller_env)?),
        };
        cells.push((cursor, name));
        cursor = cdr;
    }
    for (cell, name) in cells.into_iter().rev() {
        let tag = name.map_or(ValueId::NIL, |name| {
            heap.install_symbol_object(name, ValueId::UNBOUND, ValueId::NIL)
        });
        let mut body = heap
            .object(cell)
            .cloned()
            .ok_or(EvalError::TypeError("invalid names target"))?;
        if let RObject::Language {
            cdr, tag: label, ..
        }
        | RObject::Pairlist {
            cdr, tag: label, ..
        } = &mut body
        {
            *cdr = cursor;
            *label = tag;
        }
        let (attrs, s4) = heap
            .get(cell)
            .map(|slot| (slot.attrib, slot.flags.s4()))
            .ok_or(EvalError::TypeError("invalid names target"))?;
        cursor = heap.alloc(body);
        if let Some(slot) = heap.get_mut(cursor) {
            slot.attrib = attrs;
            slot.flags.set_s4(s4);
        }
    }
    Ok(cursor)
}

#[cfg(test)]
pub(super) fn names_attr_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    names_attr_assign(heap, interner, obj, value, ValueId::EMPTY_ENV).map_err(names_error)
}

/// attr(x, "names") <- value follows GNU's lower-level namesgets path:
/// pairlists are consumed cellwise rather than through the direct
/// names<- generic's whole-object as.character conversion.
pub(super) fn names_attr_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if value == ValueId::NIL && one_dimensional(heap, interner, obj) {
        // Removing the physical attribute leaves existing dimnames intact.
        heap.check_allocation(
            heap.object(obj).map_or(0, r_core::heap::payload_estimate),
            1,
        )?;
        return copy_with_attrib(heap, interner, obj, "names", value).map_err(RSignal::from);
    }
    let value = normalize_names_value(heap, interner, obj, value, true)?;
    install_names(heap, interner, obj, value, caller_env)
}

/// `` `names<-` `` as a primitive: positional object and value.
pub fn names_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "names<-", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(probe.promised_args);
    let operands =
        r_core::prim::eval_args_rooted(heap, interner, probe.promised_args, caller_env, 2, &roots)?;
    let mut value = operands[1];
    if matches!(heap.object(operands[0]), Some(RObject::S4Object)) {
        if value == ValueId::NIL && get_attrib(heap, interner, operands[0], "names").is_none() {
            return Ok(operands[0]);
        }
        let class = data_class(heap, interner, operands[0]);
        let class = string_operand(heap, interner, class).unwrap_or_else(|| "S4".to_owned());
        return Err(EvalError::Condition(format!(
            "invalid to use names()<- on an S4 object of class '{class}'"
        ))
        .into());
    }
    // do_namesgets bypasses as.character only for NULL and plain strings.
    // Evaluate the actual call in the caller so masks, methods and language
    // values all behave like R, including errors raised during coercion.
    if value != ValueId::NIL
        && !(matches!(heap.object(value), Some(RObject::String(_)))
            && heap
                .get(value)
                .is_some_and(|slot| slot.attrib == ValueId::NIL))
    {
        let head = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("as.character"),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let arg = heap.alloc(RObject::Pairlist {
            car: value,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: head,
            cdr: arg,
            tag: ValueId::NIL,
        });
        value = roots.protect(eval(heap, interner, call, caller_env)?);
    }
    // Preserve metadata a method returned and validate the result only
    // after dispatch. NULL removes dimnames for one-dimensional targets.
    let names = normalize_names_value(heap, interner, operands[0], value, true)?;
    install_names(heap, interner, operands[0], names, caller_env)
}

pub(in crate::primitives) fn setnames_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's setNames is the two-argument R-level function
    // function(object = nm, nm). The self-referential default is
    // observable in loess's setNames(nm = colnames(x)) idiom, so
    // named matching belongs in the primitive surface even though
    // most strict primitives are positional.
    let tagged = raw_args_tagged(heap, args);
    let mut object_expr = None;
    let mut nm_expr = None;
    let mut positional = Vec::new();
    for (expr, tag) in tagged {
        let name = pairlist_tag_text(heap, interner, tag);
        if name == "object" {
            object_expr = Some(expr);
        } else if name == "nm" {
            nm_expr = Some(expr);
        } else {
            positional.push(expr);
        }
    }
    if object_expr.is_none() && !positional.is_empty() {
        object_expr = Some(positional.remove(0));
    }
    if nm_expr.is_none() && !positional.is_empty() {
        nm_expr = Some(positional.remove(0));
    }
    // `setNames(, nm)` passes a missing first positional slot, which
    // triggers GNU's default `object = nm` exactly like `setNames(nm = ...)`.
    if object_expr == Some(ValueId::MISSING) {
        object_expr = None;
    }
    let (object, names) = match (object_expr, nm_expr) {
        (Some(object_expr), Some(nm_expr)) => {
            let object = eval(heap, interner, object_expr, caller_env)?;
            let object = force_if_promise(heap, interner, object)?;
            let names = eval(heap, interner, nm_expr, caller_env)?;
            let names = force_if_promise(heap, interner, names)?;
            (object, names)
        }
        (None, Some(nm_expr)) => {
            // object = nm exactly: one evaluation feeding both the
            // target and the names value.
            let names = eval(heap, interner, nm_expr, caller_env)?;
            let names = force_if_promise(heap, interner, names)?;
            (names, names)
        }
        _ => {
            return Err(EvalError::Condition(
                "argument \"nm\" is missing, with no default".to_string(),
            )
            .into());
        }
    };
    names_assign_core(heap, interner, object, names).map_err(RSignal::from)
}
