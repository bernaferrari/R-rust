//! Core `attr`, `attributes`, `attrib_*`, removal, reorder, and `sQuote` helpers.

use super::super::*;
use super::class::{basic_class_assignment, validate_class_value};
use super::dim::{assign_time_parameters, dim_assign_core, set_dimnames};
use super::names::{names_attr_assign, raw_names, tagged_copy};

/// GNU base `sQuote` for deprecation messages: the default TRUE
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

pub(in crate::primitives) fn squote_joined(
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
            slot.flags.set_s4(false);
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
                let materialized = materialize_operand(heap, value)?;
                coercion::coerce_character(heap, interner, materialized)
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
        Some(RObject::String(_)) => {
            return Err(EvalError::Condition("'name' must be a scalar string".to_string()).into());
        }
        _ => {
            return Err(EvalError::Condition(
                "'name' must be non-null character string".to_string(),
            )
            .into());
        }
    };
    if name == "\0NA" {
        return Err(
            EvalError::Condition("'name' must be non-null character string".to_string()).into(),
        );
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
    // GNU's NULL behavior exactly — clearing an attribute on NULL answers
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
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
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
                slot.flags.set_s4(false);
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

/// Copy an object dropping one attribute — attribute removal exactly as
/// GNU's attr(x, "name") <- NULL semantics.
pub fn remove_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    name: &str,
) -> Result<ValueId, EvalError> {
    // Reuse the checked chain rebuild. Environment attributes are
    // shared by reference, so cloning the frame would split aliases.
    if get_attrib(heap, interner, value, name).is_none() {
        return Ok(value);
    }
    copy_with_attrib(heap, interner, value, name, ValueId::NIL)
}

/// Remove one attribute exactly as unname needs — the chain rebuilt
/// without the named entry.
pub fn strip_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    name: &str,
) -> EvalResult {
    remove_attrib(heap, interner, value, name).map_err(RSignal::from)
}

/// Reorder an object's attribute chain while preserving every attribute
/// value. GNU's structure() insertion order is user-visible through
/// attributes(), and expand.grid's out.attrs must sit between names and
/// the class/row.names pair exactly as the R-level constructor arranges.
pub(in crate::primitives) fn reorder_attributes(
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
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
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
