use super::*;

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
    // POSIXlt lattice reading its time-point names through the year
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
        let names = r_core::env::frame_symbols(heap, operands[0])
            .into_iter()
            .map(|symbol| {
                let name = interner.symbol_name(symbol).to_owned();
                interner.intern_string(&name)
            })
            .collect();
        return Ok(heap.alloc(RObject::String(names)));
    }
    raw_names(heap, interner, operands[0])
}

fn one_dimensional(heap: &Heap, interner: &mut SymbolInterner, obj: ValueId) -> bool {
    get_attrib(heap, interner, obj, "dim").is_some_and(
        |dim| matches!(heap.object(dim), Some(RObject::Integer(dims)) if dims.len() == 1),
    )
}

pub(super) fn raw_names(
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
        let (mut labels, reservation) = super::coercion::label_buffer(heap, len)?;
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

pub(super) fn names_target_length(heap: &Heap, obj: ValueId) -> Result<usize, EvalError> {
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

pub(super) fn pad_or_check_names(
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
        RSignal::Error(error) => error,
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
            let converted = super::coercion::coerce_character_storage(heap, interner, value)
                .map_err(names_error)?;
            if let Some(labels) = get_attrib(heap, interner, value, "names") {
                return copy_with_attrib(heap, interner, converted, "names", labels);
            }
            Ok(converted)
        }
        Some(object) if r_core::altrep::vector_len(object).is_some() => {
            let converted = super::coercion::coerce_character_storage(heap, interner, value)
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
    let (mut out, reservation) = super::coercion::label_buffer(heap, target_len)?;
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
pub(super) fn install_tag(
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

fn tagged_copy(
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
            .map(|slot| (slot.attrib, slot.flags.s4))
            .ok_or(EvalError::TypeError("invalid names target"))?;
        cursor = heap.alloc(body);
        if let Some(slot) = heap.get_mut(cursor) {
            slot.attrib = attrs;
            slot.flags.s4 = s4;
        }
    }
    Ok(cursor)
}

#[cfg(test)]
fn names_attr_assign_core(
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
fn names_attr_assign(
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

/// GNU base `sQuote` for the deprecation-message lattice: the default TRUE
/// follows the oracle's UTF-8 locale, FALSE and NULL keep ASCII apostrophes,
/// and the TeX/UTF-8/explicit-character spellings override exactly as
/// base/R/character.R arranges.
pub(crate) fn squote_marks(heap: &Heap, interner: &mut SymbolInterner) -> (String, String) {
    let mut before = "'".to_string();
    let mut after = "'".to_string();
    let Some(option) = lookup_option(heap, interner, "useFancyQuotes") else {
        return (before, after);
    };
    match heap.object(option) {
        Some(RObject::Logical(values))
            if values.first() == Some(&1)
                && heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8 =>
        {
            before = "‘".to_string();
            after = "’".to_string();
        }
        Some(RObject::String(_)) => {
            let values = string_vec(heap, interner, option);
            match values.first().map(String::as_str) {
                Some("TeX") => {
                    before = "`".to_string();
                    after = "'".to_string();
                }
                Some("UTF-8") => {
                    before = "‘".to_string();
                    after = "’".to_string();
                }
                _ => {}
            }
            if values.len() >= 4 {
                before = values[0].clone();
                after = values[1].clone();
            }
        }
        _ => {}
    }
    (before, after)
}

pub(super) fn squote_joined(
    heap: &Heap,
    interner: &mut SymbolInterner,
    names: &[String],
) -> String {
    let (before, after) = squote_marks(heap, interner);
    names
        .iter()
        .map(|name| format!("{before}{name}{after}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Generic named-attribute getter: NULL when absent, exactly GNU.
pub fn attrib_getter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    attr: &str,
) -> EvalResult {
    let mut effective_args = args;
    if attr == "dimnames" {
        // dimnames is one of GNU's internal generic primitives; tsp and
        // levels share this attribute helper but are not generic here.
        let probe = dispatch_or_eval_probe(heap, interner, "dimnames", args, caller_env)?;
        if let Some(dispatched) = probe.dispatched {
            return Ok(dispatched);
        }
        effective_args = probe.promised_args;
    }
    let operands = eval_args(heap, interner, effective_args, caller_env, 1)?;
    match get_attrib(heap, interner, operands[0], attr) {
        Some(v) => Ok(v),
        None => Ok(ValueId::NIL),
    }
}

/// Generic attribute replacement primitive: `(object, value)` attaches the
/// value under the attribute name through copy-on-write discipline.
/// GNU's classgets validation for a class value about to be installed:
/// `coerce` is class<-'s R_set_class lane (non-character values coerce to
/// character); oldClass<- and attr(x, "class")<- reject them. A "factor"
/// class requires integer data.
fn validate_class_value(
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
fn basic_class_assignment(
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
        && slot.flags.s4
    {
        slot.flags.s4 = false;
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

pub fn attrib_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    attr: &str,
) -> EvalResult {
    let mut effective_args = args;
    if attr == "dimnames" {
        let probe = dispatch_or_eval_probe(heap, interner, "dimnames<-", args, caller_env)?;
        if let Some(dispatched) = probe.dispatched {
            return Ok(dispatched);
        }
        effective_args = probe.promised_args;
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(effective_args);
    let mut operands =
        r_core::prim::eval_args_rooted(heap, interner, effective_args, caller_env, 2, &roots)?;
    let (attr, coerce_class) = match attr {
        "\0oldClass" => ("class", false),
        "class" => ("class", true),
        other => (other, false),
    };
    if attr == "class" {
        operands[1] = roots.protect(validate_class_value(
            heap,
            interner,
            operands[0],
            operands[1],
            coerce_class,
        )?);
        if let Some(RObject::Symbol { name, .. }) = heap.object(operands[0])
            && (operands[1] == ValueId::NIL || vector_length(heap, operands[1]) == Some(0))
        {
            let name = *name;
            if coerce_class && interner.symbol_is_s4(name) {
                let warning = if operands[1] == ValueId::NIL {
                    "Setting class(x) to NULL;   result will no longer be an S4 object"
                } else {
                    "Setting class(x) to \"NA\" sets attribute to NULL; result will no longer be an S4 object"
                };
                signal_warning(heap, interner, warning, caller_env)?;
            }
            interner.set_symbol_s4(name, false);
            return Ok(operands[0]);
        }
        if coerce_class
            && let Some(result) =
                basic_class_assignment(heap, interner, operands[0], operands[1], caller_env)?
        {
            return Ok(result);
        }
        // Both setters remove empty classes. Only oldClass<- always
        // clears the S4 bit, including when installing a nonempty class.
        let class = if vector_length(heap, operands[1]) == Some(0) {
            ValueId::NIL
        } else {
            operands[1]
        };
        let object = copy_with_attrib(heap, interner, operands[0], attr, class)?;
        if !coerce_class && let Some(slot) = heap.get_mut(object) {
            slot.flags.s4 = false;
        }
        return Ok(object);
    }
    // GNU's dimnames<-.data.frame discipline exactly — the frame never
    // carries the dimnames attribute; the assignment decomposes into
    // row.names and names, each element coerced as.character first.
    if attr == "dimnames" && data_frame_shape(heap, interner, operands[0]).is_some() {
        let Some((nrow, ncol)) = data_frame_shape(heap, interner, operands[0]) else {
            unreachable!()
        };
        let elements = match heap.object(operands[1]) {
            Some(RObject::List(items)) if items.len() == 2 => items.clone(),
            _ => {
                return Err(EvalError::Condition(
                    "invalid 'dimnames' given for data frame".to_string(),
                )
                .into());
            }
        };
        let coerce = |heap: &mut Heap,
                      interner: &mut SymbolInterner,
                      value: ValueId|
         -> Result<ValueId, RSignal> {
            if matches!(heap.object(value), Some(RObject::String(_))) {
                Ok(value)
            } else {
                let texts = strings_of_value(heap, interner, value).map_err(RSignal::from)?;
                Ok(heap.alloc(RObject::String(texts)))
            }
        };
        let rows_value = coerce(heap, interner, elements[0])?;
        let cols_value = coerce(heap, interner, elements[1])?;
        let rows_len = vector_length(heap, rows_value).unwrap_or(0);
        let cols_len = vector_length(heap, cols_value).unwrap_or(0);
        if rows_len != nrow || cols_len != ncol {
            return Err(EvalError::Condition(
                "invalid 'dimnames' given for data frame".to_string(),
            )
            .into());
        }
        let cleared = copy_with_attrib(heap, interner, operands[0], "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
        let with_rows = copy_with_attrib(heap, interner, cleared, "row.names", rows_value)
            .map_err(RSignal::from)?;
        return copy_with_attrib(heap, interner, with_rows, "names", cols_value)
            .map_err(RSignal::from);
    }
    if attr == "dimnames" {
        return set_dimnames(heap, interner, operands[0], operands[1], caller_env);
    }
    copy_with_attrib(heap, interner, operands[0], attr, operands[1]).map_err(RSignal::from)
}

fn set_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's array dimnames replacement exactly: the value is a list whose
    // length may be short — missing tail elements pad as NULL — but never
    // longer than dim; each non-NULL element coerces as.character, a
    // zero-length element settling as NULL exactly as character(0) does.
    if value != ValueId::NIL
        && let Some(dim_id) = get_attrib(heap, interner, object, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
    {
        let Some(RObject::List(items)) = heap.object(value).cloned() else {
            return Err(EvalError::Condition("'dimnames' must be a list".to_string()).into());
        };
        if items.is_empty() {
            return copy_with_attrib(heap, interner, object, "dimnames", ValueId::NIL)
                .map_err(RSignal::from);
        }
        if items.len() > dims.len() {
            return Err(EvalError::Condition(format!(
                "length of 'dimnames' [{}] must match that of 'dims' [{}]",
                items.len(),
                dims.len()
            ))
            .into());
        }
        let mut padded = Vec::with_capacity(dims.len());
        for (index, &extent) in dims.iter().enumerate() {
            let mut element = items.get(index).copied().unwrap_or(ValueId::NIL);
            if element != ValueId::NIL {
                if !matches!(heap.object(element), Some(RObject::String(_))) {
                    let texts = strings_of_value(heap, interner, element).map_err(RSignal::from)?;
                    element = heap.alloc(RObject::String(texts));
                }
                let len = vector_length(heap, element).unwrap_or(0);
                if len == 0 {
                    element = ValueId::NIL;
                } else if len != extent.max(0) as usize {
                    return Err(EvalError::Condition(format!(
                        "length of 'dimnames' [{}] not equal to array extent",
                        index + 1
                    ))
                    .into());
                }
            }
            padded.push(element);
        }
        // Preserve labels on the dimension list, including unnamed margins.
        let attrs = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
        let object = if let [axis] = padded.as_slice()
            && *axis != ValueId::NIL
            && matches!(heap.object(object), Some(RObject::Pairlist { .. }))
        {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(value);
            tagged_copy(heap, interner, object, *axis, true, caller_env)?
        } else {
            object
        };
        let validated = heap.alloc(RObject::List(padded));
        if let Some(slot) = heap.get_mut(validated) {
            slot.attrib = attrs;
        }
        return copy_with_attrib(heap, interner, object, "dimnames", validated)
            .map_err(RSignal::from);
    }
    if value != ValueId::NIL {
        return Err(EvalError::TypeError("'dimnames' applied to non-array").into());
    }
    copy_with_attrib(heap, interner, object, "dimnames", value).map_err(RSignal::from)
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

pub(super) fn data_class(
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

/// rownames/colnames: element one/two of the dimnames attribute, honoring
/// GNU's `do.NULL = TRUE` and `prefix = "row" | "col"` arguments.
pub fn rowcolnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    rows: bool,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "do.NULL", "prefix"],
    )?;
    let x = slots[0].ok_or_else(|| {
        RSignal::from(EvalError::Condition(
            "argument \"x\" is missing, with no default".to_string(),
        ))
    })?;
    let do_null = slots[1]
        .and_then(|v| logical_or_na(heap, v))
        .unwrap_or(true);
    let prefix = slots[2]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| if rows { "row" } else { "col" }.to_string());

    let found: Option<ValueId> = if let Some(dimnames) = get_attrib(heap, interner, x, "dimnames") {
        let index = if rows { 0 } else { 1 };
        match heap.object(dimnames) {
            Some(RObject::List(items)) => items
                .get(index)
                .copied()
                .filter(|&v| v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil))),
            _ => None,
        }
    } else if !rows
        && super::dataframe::data_frame_shape(heap, interner, x).is_some()
        && let Some(names) = get_attrib(heap, interner, x, "names")
    {
        Some(names)
    } else if rows && let Some(v) = get_attrib(heap, interner, x, "row.names") {
        // rownames() exposes character labels even though the
        // data.frame attribute itself may carry GNU's integer
        // automatic row-name vector.
        let resolved = match heap.object(v) {
            Some(RObject::Integer(entries)) => {
                // The compact c(NA, -n) encoding materializes
                // the sequence; explicit NA labels read as the
                // literal text "NA" exactly as GNU.
                let values: Vec<String> =
                    if entries.len() == 2 && entries[0] == r_core::object::NA_INTEGER {
                        (1..=entries[1].unsigned_abs())
                            .map(|i| i.to_string())
                            .collect()
                    } else {
                        entries
                            .iter()
                            .map(|entry| {
                                if *entry == r_core::object::NA_INTEGER {
                                    "NA".to_string()
                                } else {
                                    entry.to_string()
                                }
                            })
                            .collect()
                    };
                let interned: Vec<_> = values
                    .iter()
                    .map(|text| interner.intern_string(text))
                    .collect();
                heap.alloc(RObject::String(interned))
            }
            _ => v,
        };
        Some(resolved)
    } else {
        None
    };

    if let Some(val) = found {
        return Ok(val);
    }
    if do_null {
        return Ok(ValueId::NIL);
    }
    let extent = if let Some((nr, nc)) = super::dataframe::data_frame_shape(heap, interner, x) {
        if rows { nr } else { nc }
    } else if let Some(dim) = get_attrib(heap, interner, x, "dim") {
        let idx = if rows { 0 } else { 1 };
        match heap.object(dim) {
            Some(RObject::Integer(dims)) => dims.get(idx).copied().unwrap_or(0).max(0) as usize,
            Some(RObject::Real(dims)) => dims.get(idx).copied().unwrap_or(0.0).max(0.0) as usize,
            _ => 0,
        }
    } else {
        0
    };
    if extent == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let interned: Vec<_> = (1..=extent)
        .map(|i| interner.intern_string(&format!("{prefix}{i}")))
        .collect();
    Ok(heap.alloc(RObject::String(interned)))
}

/// Replace one margin, retaining the other margins and dimension labels.
pub fn rowcolnames_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    rows: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    if rows && data_frame_shape(heap, interner, operands[0]).is_some() {
        return dataframe::set_row_names(heap, interner, operands[0], operands[1], caller_env);
    }
    // colnames<- on a data.frame writes the names attribute exactly as
    // GNU's synchronization discipline arranges — the frame's column
    // labels live in names alone, dimnames never materializing.
    if !rows && data_frame_shape(heap, interner, operands[0]).is_some() {
        if matches!(heap.object(operands[1]), Some(RObject::Nil)) {
            return copy_with_attrib(heap, interner, operands[0], "names", ValueId::NIL)
                .map_err(RSignal::from);
        }
        let texts = if matches!(heap.object(operands[1]), Some(RObject::String(_))) {
            None
        } else {
            Some(strings_of_value(heap, interner, operands[1]).map_err(RSignal::from)?)
        };
        let value = match texts {
            Some(texts) => heap.alloc(RObject::String(texts)),
            None => operands[1],
        };
        return copy_with_attrib(heap, interner, operands[0], "names", value)
            .map_err(RSignal::from);
    }
    let index = usize::from(!rows);
    let existing = get_attrib(heap, interner, operands[0], "dimnames");
    if existing.is_none() && operands[1] == ValueId::NIL {
        return Ok(operands[0]);
    }
    let rank = get_attrib(heap, interner, operands[0], "dim")
        .and_then(|dim| vector_length(heap, dim))
        .unwrap_or(0);
    if index >= rank {
        let message = if rows {
            "attempt to set 'rownames' on an object with no dimensions"
        } else {
            "attempt to set 'colnames' on an object with less than two dimensions"
        };
        return Err(EvalError::Condition(message.to_string()).into());
    }
    let mut elements = match existing.and_then(|id| heap.object(id)) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    elements.resize(rank, ValueId::NIL);
    elements[index] = operands[1];
    let labels = existing.and_then(|id| get_attrib(heap, interner, id, "names"));
    let mut list = heap.alloc(RObject::List(elements));
    if let Some(names) = labels {
        list = copy_with_attrib(heap, interner, list, "names", names)?;
    }
    set_dimnames(heap, interner, operands[0], list, caller_env)
}

/// Materialize GNU's two-element row.names encoding for the public
/// attribute surface. Internally c(NA, ±n) carries both the row count and
/// the automatic/explicit sign; attr() and attributes() answer the 1:n
/// sequence instead, exactly as GNU's row-names accessors arrange.
fn materialize_compact_row_names_attribute(
    heap: &mut Heap,
    value: ValueId,
) -> Result<Option<ValueId>, EvalError> {
    let count = match heap.object(value) {
        Some(RObject::Integer(values))
            if values.len() == 2 && values[0] == r_core::object::NA_INTEGER =>
        {
            Some(values[1].unsigned_abs() as usize)
        }
        _ => None,
    };
    let Some(count) = count else {
        return Ok(None);
    };
    heap.check_allocation(count, std::mem::size_of::<i32>())?;
    Ok(Some(
        heap.alloc(RObject::Integer((1..=count as i32).collect())),
    ))
}

/// `attr(x, which, exact = FALSE)` — single named attribute or NULL, exactly GNU.
pub fn attr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["x", "which", "exact"])?;
    let x = matched[0].ok_or(EvalError::TypeError(
        "argument \"x\" is missing, with no default",
    ))?;
    let which = matched[1].ok_or(EvalError::TypeError(
        "argument \"which\" is missing, with no default",
    ))?;
    let name = string_operand(heap, interner, which)
        .ok_or(EvalError::TypeError("attr name must be character"))?;
    let exact = matched[2].is_some_and(|v| logical_scalar(heap, v));
    if name == "names" {
        return raw_names(heap, interner, x);
    }
    if let Some(v) = get_attrib(heap, interner, x, &name) {
        if name == "row.names"
            && let Some(materialized) = materialize_compact_row_names_attribute(heap, v)?
        {
            return Ok(materialized);
        }
        return Ok(v);
    }
    if !exact && !name.is_empty() {
        let mut cursor = heap.get(x).map(|s| s.attrib).unwrap_or(ValueId::NIL);
        let mut matched_attr: Option<(String, ValueId)> = None;
        if "names".starts_with(&name) && get_attrib(heap, interner, x, "names").is_none() {
            let names = raw_names(heap, interner, x)?;
            if names != ValueId::NIL {
                matched_attr = Some(("names".to_owned(), names));
            }
        }
        let mut ambiguous = false;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            if let Some(RObject::Symbol { name: sym, .. }) = heap.object(tag) {
                let attr_name = interner.symbol_name(*sym);
                if attr_name.starts_with(&name) {
                    if matched_attr.is_some() {
                        ambiguous = true;
                        break;
                    }
                    matched_attr = Some((attr_name.to_owned(), car));
                }
            }
            cursor = cdr;
        }
        if !ambiguous && let Some((matched_name, v)) = matched_attr {
            if heap.logical_option_enabled("warnPartialMatchAttr") {
                let roots = heap.eval.eval_roots.frame();
                roots.protect(x);
                roots.protect(v);
                let call = heap.eval.primitive_call;
                signal_warning_with_call(
                    heap,
                    interner,
                    &format!("partial match of '{name}' to '{matched_name}'"),
                    caller_env,
                    call,
                )?;
            }
            if matched_name == "names" {
                return raw_names(heap, interner, x);
            }
            if matched_name == "row.names"
                && let Some(materialized) = materialize_compact_row_names_attribute(heap, v)?
            {
                return Ok(materialized);
            }
            return Ok(v);
        }
    }
    Ok(ValueId::NIL)
}

/// `attr<-(x, which, value)` — the replacement form the general desugar
/// dispatches: object, attribute name, value matched by formal name.
pub fn attr_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let matched = r_core::prim::eval_matched_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        &["x", "which", "value"],
        &roots,
    )?;
    let x = matched[0].ok_or(EvalError::TypeError(
        "argument \"x\" is missing, with no default",
    ))?;
    let which = matched[1].ok_or(EvalError::TypeError(
        "argument \"which\" is missing, with no default",
    ))?;
    let value = matched[2].ok_or(EvalError::TypeError(
        "argument \"value\" is missing, with no default",
    ))?;
    // GNU's do_attrgets: the name must be one non-NA string; the empty
    // name fails as install("") does.
    let name = match heap.object(which) {
        Some(RObject::String(v)) if v.len() == 1 => interner.string_text(v[0]).to_string(),
        _ => {
            return Err(EvalError::Condition("'name' must be a scalar string".to_string()).into());
        }
    };
    if name == "\0NA" {
        return Err(EvalError::Condition("'name' must be a scalar string".to_string()).into());
    }
    if name.is_empty() {
        return Err(
            EvalError::Condition("attempt to use zero-length variable name".to_string()).into(),
        );
    }
    let value = if name == "class" {
        validate_class_value(heap, interner, x, value, false)?
    } else if name == "row.names"
        && let Some(RObject::Integer(rows)) = heap.object(value)
        && rows.len() > 2
        && rows.iter().copied().eq(1..=rows.len() as i32)
    {
        // Explicit 1:n row names use a positive compact length. Keep
        // automatic (negative) encodings and one- or two-row values intact.
        heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER,
            rows.len() as i32,
        ]))
    } else {
        value
    };
    // GNU's NULL lattice exactly — clearing an attribute on NULL answers
    // NULL unchanged, while setting one raises the dedicated error.
    if x == ValueId::NIL {
        if value == ValueId::NIL {
            return Ok(ValueId::NIL);
        }
        return Err(EvalError::TypeError("attempt to set an attribute on NULL").into());
    }
    if name == "names" {
        return names_attr_assign(heap, interner, x, value, caller_env);
    }
    if name == "tsp" && value != ValueId::NIL {
        return assign_time_parameters(heap, interner, x, value);
    }
    if name == "dimnames" {
        return set_dimnames(heap, interner, x, value, caller_env);
    }
    // attr(x, "dim")<- is the same validated integer-coercing reshape as
    // dim<- in GNU, not a raw attribute write.
    if name == "dim" {
        return dim_assign_core(heap, interner, x, value, caller_env);
    }
    // GNU classgets treats a zero-length character class vector exactly
    // like NULL: the attribute is removed and the object bit clears.
    if name == "class" && vector_length(heap, value) == Some(0) {
        return copy_with_attrib(heap, interner, x, &name, ValueId::NIL).map_err(RSignal::from);
    }
    copy_with_attrib(heap, interner, x, &name, value).map_err(RSignal::from)
}

/// `attributes(x)` — every attribute as a named list, NULL when bare.
pub fn attributes_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut values: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    if !heap.is_dots(operands[0])
        && matches!(heap.object(operands[0]), Some(RObject::Pairlist { .. }))
    {
        let tags = raw_names(heap, interner, operands[0])?;
        if tags != ValueId::NIL {
            names.push("names".to_string());
            values.push(tags);
        }
    }
    let mut cursor = chain;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let parts = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let (raw_value, next, tag) = parts;
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let text = interner.symbol_name(*name).to_string();
            let value = if text == "names" {
                raw_names(heap, interner, operands[0])?
            } else if text == "row.names" {
                materialize_compact_row_names_attribute(heap, raw_value)?.unwrap_or(raw_value)
            } else {
                raw_value
            };
            names.push(text);
            values.push(value);
        }
        cursor = next;
    }
    if values.is_empty() {
        return Ok(ValueId::NIL);
    }
    let list = heap.alloc(RObject::List(values));
    let interned: Vec<r_core::intern::InternedStr> =
        names.iter().map(|n| interner.intern_string(n)).collect();
    let names_obj = heap.alloc(RObject::String(interned));
    copy_with_attrib(heap, interner, list, "names", names_obj).map_err(RSignal::from)
}

/// `attributes<-(x, value)` — wholesale attribute replacement: value is a
/// named list whose entries become the object's attributes, NULL clears all.
pub fn attributes_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let value = operands[1];
    // GNU's do_attributesgets: the value must be a list or
    // NULL, every element named, "dim" installed before the rest, and each
    // attribute routed through its validating setter.
    let items: &[ValueId] = match heap.object(value) {
        _ if value == ValueId::NIL => &[],
        Some(RObject::Nil) => &[],
        Some(RObject::List(items)) => items,
        _ => {
            return Err(
                EvalError::Condition("attributes must be a list or NULL".to_string()).into(),
            );
        }
    };
    let mut name_vec: Vec<String> = get_attrib(heap, interner, value, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    if !items.is_empty() && name_vec.is_empty() {
        return Err(EvalError::Condition("attributes must be named".to_string()).into());
    }
    // do_attributesgets validates names from the second element onward.
    // The first empty name instead fails at symbol installation.
    for (index, name) in name_vec.iter_mut().enumerate().take(items.len()) {
        if name == "\0NA" {
            *name = "NA".to_owned();
        } else if index > 0 && name.is_empty() {
            return Err(EvalError::Condition(format!(
                "all attributes must have names [{} does not]",
                index + 1
            ))
            .into());
        }
    }
    if name_vec.first().is_some_and(String::is_empty) {
        return Err(EvalError::TypeError("attempt to use zero-length variable name").into());
    }
    let nattrs = items.len();
    // Symbols are interned. Never clear a shared slot in place. Nonempty
    // replacements still go through the ordered validators below, which
    // can reject a particular attribute before the generic symbol check.
    let mut object = if let Some(RObject::Symbol { name, .. }) = heap.object(operands[0]) {
        if nattrs == 0 {
            interner.set_symbol_s4(*name, false);
        }
        operands[0]
    } else {
        let copy = match heap.object(operands[0]) {
            // Unlike attr<-, attributes<- promotes NULL to an empty list
            // for every list RHS, including list().
            _ if (operands[0] == ValueId::NIL
                || matches!(heap.object(operands[0]), Some(RObject::Nil)))
                && matches!(heap.object(value), Some(RObject::List(_))) =>
            {
                heap.alloc(RObject::List(Vec::new()))
            }
            // Pairlist names are stored on the spine. Clear them on a
            // detached copy before applying any new names. Calls keep tags.
            Some(RObject::Pairlist { .. }) => {
                tagged_copy(heap, interner, operands[0], ValueId::NIL, false, caller_env)?
            }
            _ => copy_with_attrib(heap, interner, operands[0], "\0clearall", ValueId::NIL)?,
        };
        if let Some(slot) = heap.get_mut(copy) {
            slot.attrib = ValueId::NIL;
            if nattrs == 0 {
                slot.flags.s4 = false;
            }
        }
        copy
    };
    // Move the first dim entry ahead of all other attributes. Read each
    // element from the rooted list after any prior handler has returned.
    let dim = name_vec.iter().take(nattrs).position(|name| name == "dim");
    for index in dim
        .into_iter()
        .chain((0..nattrs).filter(|&i| Some(i) != dim))
    {
        let Some(name) = name_vec.get(index) else {
            return Err(EvalError::TypeError("attributes must be named").into());
        };
        let Some(RObject::List(items)) = heap.object(value) else {
            return Err(EvalError::TypeError("attributes must be a list or NULL").into());
        };
        let item = *items
            .get(index)
            .ok_or(EvalError::TypeError("attribute value missing"))?;
        let current = heap.eval.eval_roots.frame();
        current.protect(object);
        object = match name.as_str() {
            "names" => names_attr_assign(heap, interner, object, item, caller_env)?,
            "dim" => dim_assign_core(heap, interner, object, item, caller_env)?,
            "dimnames" => set_dimnames(heap, interner, object, item, caller_env)?,
            "class" => {
                let item = validate_class_value(heap, interner, object, item, false)?;
                // A previous class entry may already have been installed.
                // A later empty value removes it, including in structure().
                let class = if vector_length(heap, item) == Some(0) {
                    ValueId::NIL
                } else {
                    item
                };
                copy_with_attrib(heap, interner, object, "class", class)?
            }
            _ => copy_with_attrib(heap, interner, object, name, item).map_err(RSignal::from)?,
        };
    }
    Ok(object)
}

/// `length<-(x, n)` — resize: truncation drops the tail, extension pads
/// with the type's NA exactly as GNU.
pub fn length_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's internal genericity exactly as length<- arranges: a classed
    // object dispatches `length<-.<class>` when the method resolves — the
    // POSIXlt lattice resizing every component through the method rather
    // than the bare vector resize — unclassed objects and methodless
    // classes falling through to the primitive resize lattice. The strict
    // arguments evaluate once before the probe exactly as GNU's single
    // evaluation arranges.
    if let Some(result) =
        try_method_dispatch_evaluated(heap, interner, "length<-", args, &operands, caller_env)?
    {
        return Ok(result);
    }
    let target = match heap.object(operands[1]) {
        Some(RObject::Real(v)) if !v.is_empty() && !v[0].is_nan() && v[0] >= 0.0 => v[0] as usize,
        Some(RObject::Integer(v))
            if !v.is_empty() && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            v[0] as usize
        }
        _ => return Err(EvalError::Condition("invalid value".to_string()).into()),
    };
    let object = heap
        .object(operands[0])
        .cloned()
        .ok_or(EvalError::TypeError("length target missing"))?;
    let resized = match object {
        RObject::Real(mut v) => {
            v.resize(target, f64::from_bits(r_core::object::NA_REAL_BITS));
            RObject::Real(v)
        }
        RObject::Integer(mut v) => {
            v.resize(target, r_core::object::NA_INTEGER);
            RObject::Integer(v)
        }
        RObject::Logical(mut v) => {
            v.resize(target, r_core::object::NA_INTEGER);
            RObject::Logical(v)
        }
        RObject::String(mut v) => {
            let na = interner.intern_string("\0NA");
            v.resize(target, na);
            RObject::String(v)
        }
        RObject::List(mut v) => {
            v.resize(target, ValueId::NIL);
            RObject::List(v)
        }
        RObject::Expression(mut v) => {
            v.resize(target, ValueId::NIL);
            RObject::Expression(v)
        }
        RObject::Nil => {
            if target == 0 {
                return Ok(ValueId::NIL);
            }
            RObject::List(vec![ValueId::NIL; target])
        }
        RObject::Pairlist { .. } => {
            if target == 0 {
                return Ok(ValueId::NIL);
            }
            let mut cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(target);
            let mut cursor = operands[0];
            while cells.len() < target {
                match pairlist_parts(heap, cursor) {
                    Some((car, next, tag)) => {
                        cells.push((car, tag));
                        if next == ValueId::NIL {
                            break;
                        }
                        cursor = next;
                    }
                    None => break,
                }
            }
            while cells.len() < target {
                cells.push((ValueId::NIL, ValueId::NIL));
            }
            let mut chain = ValueId::NIL;
            for (car, tag) in cells.into_iter().rev() {
                chain = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: chain,
                    tag,
                });
            }
            return Ok(chain);
        }
        RObject::Complex(mut v) => {
            v.resize(
                target,
                r_core::object::RComplex {
                    r: f64::from_bits(r_core::object::NA_REAL_BITS),
                    i: f64::from_bits(r_core::object::NA_REAL_BITS),
                },
            );
            RObject::Complex(v)
        }
        RObject::Raw(mut v) => {
            v.resize(target, 0u8);
            RObject::Raw(v)
        }
        _ => return Err(EvalError::TypeError("length replacement target").into()),
    };
    // GNU drops dim/dimnames on resize; names survive and pad with empty
    // strings when the vector extends.
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let id = heap.alloc(resized);
    if let Some(slot) = heap.get_mut(id) {
        slot.attrib = chain;
    }
    let id = remove_attrib(heap, interner, id, "dim").map_err(RSignal::from)?;
    let id = remove_attrib(heap, interner, id, "dimnames").map_err(RSignal::from)?;
    if let Some(names_id) = get_attrib(heap, interner, id, "names")
        && let Some(RObject::String(vals)) = heap.object(names_id)
    {
        let mut vals = vals.clone();
        if vals.len() != target {
            let empty = interner.intern_string("");
            vals.resize(target, empty);
            let names_obj = heap.alloc(RObject::String(vals));
            return copy_with_attrib(heap, interner, id, "names", names_obj).map_err(Into::into);
        }
    }
    Ok(id)
}

/// Copy an object dropping one attribute — attribute removal exactly as
/// GNU's attr(x, "name") <- NULL semantics.
pub fn remove_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    name: &str,
) -> Result<ValueId, EvalError> {
    let chain = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut kept: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = chain;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let attr_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        if attr_name != name {
            kept.push((attr_name, car));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let stripped = heap.alloc(heap.object(value).cloned().unwrap_or(RObject::Nil));
    let mut result = stripped;
    for (attr_name, attr_value) in kept.into_iter() {
        result = copy_with_attrib(heap, interner, result, &attr_name, attr_value)?;
    }
    Ok(result)
}

/// Remove one attribute exactly as unname needs — the chain rebuilt
/// without the named entry.
pub fn strip_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    name: &str,
) -> EvalResult {
    let _ = interner;
    // Attributes live on the object — clearing names means overwriting
    // with NULL exactly as attr(x, "names") <- NULL. If the attribute
    // store is a chain walk, the empty assignment drops the entry.
    match get_attrib(heap, interner, value, name) {
        // copy_with_attrib treats the NIL sentinel as removal exactly as
        // GNU's attr(x, "names") <- NULL.
        Some(_) => {
            copy_with_attrib(heap, interner, value, name, ValueId::NIL).map_err(RSignal::from)
        }
        None => Ok(value),
    }
}

/// Truncate or recycle a vector to an exact length — GNU's length.out
/// semantics shared by rep and rep_len.
pub fn resize_vector(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target: usize,
) -> Result<ValueId, RSignal> {
    macro_rules! resize {
        ($variant:ident, $empty:expr) => {
            if let Some(RObject::$variant(vals)) = heap.object(value) {
                if vals.len() == target {
                    return Ok(value);
                }
                if vals.is_empty() {
                    return Ok(heap.alloc(RObject::$variant(vec![$empty; target])));
                }
                let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()].clone()).collect();
                return Ok(heap.alloc(RObject::$variant(out)));
            }
        };
    }
    resize!(Integer, r_core::object::NA_INTEGER);
    resize!(Logical, r_core::object::NA_INTEGER);
    resize!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    resize!(String, interner.intern_string("\0NA"));
    resize!(Raw, 0u8);
    resize!(
        Complex,
        r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: f64::from_bits(r_core::object::NA_REAL_BITS)
        }
    );
    if let Some(RObject::List(vals)) = heap.object(value) {
        if vals.len() == target {
            return Ok(value);
        }
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::List(vec![ValueId::NIL; target])));
        }
        let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()]).collect();
        return Ok(heap.alloc(RObject::List(out)));
    }
    if let Some(RObject::Expression(vals)) = heap.object(value) {
        if vals.len() == target {
            return Ok(value);
        }
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::Expression(vec![ValueId::NIL; target])));
        }
        let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()]).collect();
        return Ok(heap.alloc(RObject::Expression(out)));
    }
    Ok(value)
}

/// dim(x) <- value — GNU's dimension assignment exactly: NULL strips the
/// attribute, character/numeric inputs truncate through integer coercion,
/// NA dims and product mismatches raise the exact errors, and names plus
/// incompatible dimnames drop with the reshape.
pub fn dim_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "dim<-", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 2)?;
    // Only dim<- removes names. Direct attr(x, "dim") assignment preserves them.
    let result = dim_assign_core(heap, interner, operands[0], operands[1], caller_env)?;
    if get_attrib(heap, interner, result, "names").is_some() {
        return copy_with_attrib(heap, interner, result, "names", ValueId::NIL)
            .map_err(RSignal::from);
    }
    Ok(result)
}

fn dim_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // NULL removes the dimension exactly as GNU.
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        let stripped =
            copy_with_attrib(heap, interner, object, "dim", ValueId::NIL).map_err(RSignal::from)?;
        let stripped = copy_with_attrib(heap, interner, stripped, "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
        return Ok(stripped);
    }
    if !matches!(heap.object(object), Some(RObject::Pairlist { .. }))
        && heap
            .object(object)
            .and_then(r_core::altrep::vector_len)
            .is_none()
    {
        return Err(EvalError::TypeError(
            "invalid first argument, must be vector (list or atomic)",
        )
        .into());
    }
    // dimgets requires an atomic vector. as.integer also accepts lists,
    // which are not valid replacements here.
    if !matches!(
        heap.object(value),
        Some(
            RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Real(_)
                | RObject::String(_)
                | RObject::Complex(_)
                | RObject::Raw(_)
                | RObject::Altrep(_)
        )
    ) {
        return Err(EvalError::TypeError("invalid second argument, must be vector or NULL").into());
    }
    let dim = coerce_integer(heap, interner, value, caller_env)?;
    let Some(RObject::Integer(dims)) = heap.object(dim) else {
        return Err(EvalError::TypeError("invalid second argument, must be vector or NULL").into());
    };
    if dims.is_empty() {
        return Err(EvalError::TypeError("'dim' cannot be of length 0").into());
    }
    if dims.contains(&r_core::object::NA_INTEGER) {
        return Err(EvalError::TypeError("the dims contain missing values").into());
    }
    if dims.iter().any(|d| *d < 0) {
        return Err(EvalError::TypeError("the dims contain negative values").into());
    }
    // R_XLEN_T_MAX is 2^52. A zero extent makes the entire array empty,
    // including when the product of earlier dimensions would overflow.
    let product = if dims.contains(&0) {
        0
    } else {
        dims.iter()
            .try_fold(1i64, |n, &d| {
                n.checked_mul(i64::from(d)).filter(|&size| size <= 1 << 52)
            })
            .ok_or(EvalError::TypeError("too many elements specified"))?
    };
    let length = names_target_length(heap, object)? as i64;
    if product != length {
        return Err(EvalError::Condition(format!(
            "dims [product {}] do not match the length of object [{}]",
            product, length
        ))
        .into());
    }
    let mut dim_obj = dim;
    let result = if get_attrib(heap, interner, object, "dimnames").is_some() {
        copy_with_attrib(heap, interner, object, "dimnames", ValueId::NIL).map_err(RSignal::from)?
    } else {
        object
    };
    // GNU stores the dimension as a vector object rather than stripping
    // its metadata: names(dim(x)) therefore survives dim<- and aperm can
    // permute those names later. Coercion still rebuilds the integer
    // payload, so carry the names attribute explicitly.
    if let Some(dim_names) = get_attrib(heap, interner, value, "names") {
        dim_obj =
            copy_with_attrib(heap, interner, dim_obj, "names", dim_names).map_err(RSignal::from)?;
    }
    copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
}

/// Reorder an object's attribute chain while preserving every attribute
/// value. GNU's structure() insertion order is user-visible through
/// attributes(), and expand.grid's out.attrs must sit between names and
/// the class/row.names pair exactly as the R-level constructor arranges.
pub(super) fn reorder_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    order: &[&str],
) -> Result<ValueId, EvalError> {
    let body = heap
        .object(obj)
        .cloned()
        .ok_or(EvalError::TypeError("attribute target missing"))?;
    let original_chain = heap
        .get(obj)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut entries: Vec<(String, ValueId, ValueId)> = Vec::new();
    let mut cursor = original_chain;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                let name = match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    _ => String::new(),
                };
                entries.push((name, *tag, *car));
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let mut ordered: Vec<(ValueId, ValueId)> = Vec::new();
    let mut used = vec![false; entries.len()];
    for wanted in order {
        if let Some(pos) = entries.iter().position(|(name, _, _)| name == wanted) {
            used[pos] = true;
            ordered.push((entries[pos].1, entries[pos].2));
        }
    }
    for (pos, (_, tag, car)) in entries.iter().enumerate() {
        if !used[pos] {
            ordered.push((*tag, *car));
        }
    }
    let mut chain = ValueId::NIL;
    for (tag, car) in ordered.into_iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car,
            cdr: chain,
            tag,
        });
    }
    let copy = heap.alloc(body);
    if let Some(slot) = heap.get_mut(copy) {
        slot.attrib = chain;
    }
    Ok(copy)
}

pub(super) fn dot_class2_builtin(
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

pub(super) fn tsp_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // tsp<- coerces its value to double exactly as GNU's time
    // series parameter discipline; NULL removes the attribute.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    if matches!(heap.object(operands[1]), Some(RObject::Nil)) || operands[1] == ValueId::NIL {
        let mut out = remove_attrib(heap, interner, operands[0], "tsp").map_err(RSignal::from)?;
        if let Some(cls) = get_attrib(heap, interner, out, "class")
            && let Some(RObject::String(names)) = heap.object(cls).cloned()
        {
            let kept: Vec<_> = names
                .into_iter()
                .filter(|s| {
                    let t = interner.string_text(*s);
                    t != "ts" && t != "mts"
                })
                .collect();
            if kept.is_empty() {
                out = remove_attrib(heap, interner, out, "class").map_err(RSignal::from)?;
            } else {
                let new_cls = heap.alloc(RObject::String(kept));
                out = copy_with_attrib(heap, interner, out, "class", new_cls)
                    .map_err(RSignal::from)?;
            }
        }
        return Ok(out);
    }
    assign_time_parameters(heap, interner, operands[0], operands[1])
}

/// GNU checks the duration in time units, not in observations. The
/// frequency may be fractional and the first dimension counts matrix rows.
fn assign_time_parameters(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    value: ValueId,
) -> EvalResult {
    let invalid = EvalError::TypeError("'tsp' attribute must be numeric of length three");
    let params = match heap.object(value) {
        Some(RObject::Real(v)) if v.len() == 3 => v.clone(),
        Some(RObject::Integer(v)) if v.len() == 3 && !is_factor(heap, interner, value) => v
            .iter()
            .map(|&n| {
                if n == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    f64::from(n)
                }
            })
            .collect(),
        _ => return Err(invalid.into()),
    };
    let frequency = params[2];
    if frequency <= 0.0 {
        return Err(EvalError::TypeError("invalid time series parameters specified (0)").into());
    }
    let rows = dataframe::data_frame_column_rows(heap, interner, target);
    if rows == 0 {
        return Err(EvalError::TypeError("cannot assign 'tsp' to zero-length vector").into());
    }
    let eps = lookup_option(heap, interner, "ts.eps")
        .and_then(|id| first_real(heap, id).ok())
        .unwrap_or(1e-5);
    if (params[1] - params[0] - (rows - 1) as f64 / frequency).abs() > eps {
        return Err(EvalError::TypeError("invalid time series parameters specified (1)").into());
    }
    let coerced = heap.alloc(RObject::Real(params));
    copy_with_attrib(heap, interner, target, "tsp", coerced).map_err(RSignal::from)
}

pub(super) fn setnames_builtin(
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

#[cfg(test)]
mod cycle_tests {
    use super::*;

    // A provider gets no &mut Heap. Shared provider state lets us exercise
    // the observable order of two deferred reads without aliasing the arena.
    #[derive(Debug)]
    struct DeferredScalar {
        later: std::rc::Rc<std::cell::Cell<Option<i32>>>,
        first: bool,
    }

    impl r_core::object::AltrepProvider for DeferredScalar {
        fn len(&self) -> usize {
            1
        }
        fn logical_type(&self) -> r_core::object::AltrepLogicalType {
            r_core::object::AltrepLogicalType::Integer
        }
        fn elt_int(&self, index: usize) -> Option<i32> {
            if index != 0 {
                return None;
            }
            if self.first {
                if self.later.get().is_some() {
                    self.later.set(Some(99));
                }
                Some(1)
            } else {
                self.later.get()
            }
        }
    }

    #[test]
    fn pairlist_names_read_nested_deferred_values_in_order() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let later = std::rc::Rc::new(std::cell::Cell::new(Some(2)));
        let scalar = |first| {
            RObject::Altrep(std::rc::Rc::new(DeferredScalar {
                first,
                later: later.clone(),
            }))
        };
        let target = heap.alloc(RObject::Integer(vec![5, 6]));
        let first = heap.alloc(scalar(true));
        let second = heap.alloc(scalar(false));
        let nested = heap.alloc(RObject::List(vec![second]));
        let tail = heap.alloc(RObject::Pairlist {
            car: nested,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let pair = heap.alloc(RObject::Pairlist {
            car: first,
            cdr: tail,
            tag: ValueId::NIL,
        });
        let roots = r_core::gc::RootSet {
            stack: &r_core::roots::RootStack::new(),
            table: &r_core::roots::RootTable::new(),
            extra: &[target, pair],
        };
        r_core::gc::collect(&mut heap, &roots);
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        // Enough for the result alone, but no space left to read the
        // first deferred scalar. Admission must precede the callback.
        heap.limits.memory_cap_bytes = Some(before + 16);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(later.get(), Some(2));
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        let result = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "99"]);
        assert!(matches!(heap.object(first), Some(RObject::Altrep(_))));
        assert!(matches!(heap.object(second), Some(RObject::Altrep(_))));

        r_core::gc::collect(&mut heap, &roots);
        later.set(None);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("invalid ALTREP representation"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());

        later.set(Some(7));
        let result = names_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "list(99)"]);
    }

    #[test]
    fn pairlist_names_revisit_direct_providers_but_skip_trimmed_cells() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let later = std::rc::Rc::new(std::cell::Cell::new(Some(2)));
        let mut pair = ValueId::NIL;
        for first in [false, true] {
            let car = heap.alloc(RObject::Altrep(std::rc::Rc::new(DeferredScalar {
                first,
                later: later.clone(),
            })));
            pair = heap.alloc(RObject::Pairlist {
                car,
                cdr: pair,
                tag: ValueId::NIL,
            });
        }
        let target = heap.alloc(RObject::Integer(vec![4, 5]));
        let short = heap.alloc(RObject::Integer(vec![4]));
        let result = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "99"]);
        later.set(None);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("invalid ALTREP representation"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
        let result = names_attr_assign_core(&mut heap, &mut interner, short, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1"]);
    }

    #[test]
    fn pairlist_names_nested_cycle_is_bounded() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let cycle = heap.alloc(RObject::List(vec![ValueId::NIL]));
        let Some(RObject::List(items)) = heap.object_mut(cycle) else {
            panic!()
        };
        items[0] = cycle;
        let names = heap.alloc(RObject::Pairlist {
            car: cycle,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, names),
            Err(EvalError::TypeError("cannot deparse a cyclic object"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }
}

#[cfg(test)]
mod names_spine_tests {
    use super::*;

    #[test]
    fn names_replacement_checks_pairlist_spine_before_coercion() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let pair = heap.alloc(RObject::Pairlist {
            car: target,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert!(matches!(
            names_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(pair) else {
            panic!()
        };
        *cdr = pair;
        assert!(matches!(
            names_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("cannot coerce a cyclic pairlist"))
        ));
        assert_eq!(heap.payload_bytes(), before);
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }

    #[test]
    fn names_budget_denial_precedes_altrep_materialization_and_publication() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![0, 1]));
        let scalar = heap.alloc(RObject::Altrep(std::rc::Rc::new(
            r_core::altrep::CompactSeq::int_range(7, 7).unwrap(),
        )));
        let pair = heap.alloc(RObject::Pairlist {
            car: scalar,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let short = heap.alloc(RObject::String(vec![interner.intern_string("a")]));
        let full = heap.alloc(RObject::String(vec![interner.intern_string("a"); 2]));
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        for rhs in [scalar, pair, short, full] {
            assert!(matches!(
                names_attr_assign_core(&mut heap, &mut interner, target, rhs),
                Err(EvalError::TypeError("memory limit exceeded"))
            ));
            assert!(get_attrib(&heap, &interner, target, "names").is_none());
            assert_eq!(heap.payload_bytes(), before);
            assert!(matches!(heap.object(scalar), Some(RObject::Altrep(_))));
        }
        heap.limits.memory_cap_bytes = None;
        let named = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let names = get_attrib(&heap, &interner, named, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, names), ["7", ""]);
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }

    #[test]
    fn cannot_truncate_away_a_cycle_or_mutate_the_target() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let cycle = heap.alloc(RObject::Pairlist {
            car: target,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cycle) else {
            panic!()
        };
        *cdr = cycle;
        assert!(names_attr_assign_core(&mut heap, &mut interner, target, cycle).is_err());
        assert!(names_assign_core(&mut heap, &mut interner, cycle, target).is_err());
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }
}
