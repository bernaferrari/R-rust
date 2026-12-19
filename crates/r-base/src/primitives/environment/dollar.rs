//! `$` extraction and `$<-` assignment primitives.

use super::super::*;
use super::bindings::{extracted_binding, invoke_active_write};

fn warn_dollar_match(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    object: ValueId,
    short: &str,
    name: &str,
) -> Result<(), RSignal> {
    if heap.logical_option_enabled("warnPartialMatchDollar") {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        let call = heap.eval.primitive_call;
        signal_warning_with_call(
            heap,
            interner,
            &format!("partial match of '{short}' to '{name}'"),
            caller_env,
            call,
        )?;
    }
    Ok(())
}

pub fn dollar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("$ arity").into());
    }
    let object = eval(heap, interner, parts[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    // GNU's exact rule — the name argument is never evaluated: symbols
    // answer their name directly and string constants their value,
    // anything else an error (pre-forced string promises from NextMethod also
    // resolve to their string value).
    let wanted = match heap.object(parts[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(x)) if x.len() == 1 => interner.string_text(x[0]).to_string(),
        Some(RObject::Promise { .. }) => {
            let forced = force_if_promise(heap, interner, parts[1])?;
            match heap.object(forced) {
                Some(RObject::String(x)) if x.len() == 1 => interner.string_text(x[0]).to_string(),
                _ => return Err(EvalError::TypeError("$ name must be a symbol").into()),
            }
        }
        _ => return Err(EvalError::TypeError("$ name must be a symbol").into()),
    };
    if heap.get(object).is_some_and(|slot| slot.flags.s4) {
        let name_val = heap.alloc(RObject::String(vec![interner.intern_string(&wanted)]));
        let obj_prom = heap.alloc(RObject::Promise {
            expr: parts[0],
            env: caller_env,
            value: object,
        });
        let name_prom = heap.alloc(RObject::Promise {
            expr: name_val,
            env: caller_env,
            value: name_val,
        });
        let tail = heap.alloc(RObject::Pairlist {
            car: name_prom,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let s4_args = heap.alloc(RObject::Pairlist {
            car: obj_prom,
            cdr: tail,
            tag: ValueId::NIL,
        });
        let roots = heap.eval.eval_roots.frame();
        roots.protect(s4_args);
        if let Some(dispatched) =
            s4::dispatch_primitive(heap, interner, DOLLAR, object, s4_args, caller_env)?
        {
            return Ok(dispatched);
        }
    }
    if let Some(class_attr) = get_attrib(heap, interner, object, "class") {
        let classes = string_vec(heap, interner, class_attr);
        let base_s3_table = heap.packages.base_namespace_id.and_then(|base_ns| {
            let tbl_sym = interner.intern_symbol(".__S3MethodsTable__.");
            r_core::env::lookup_in_frame(heap, base_ns, tbl_sym).map(|b| b.value)
        });
        for (index, cls) in classes.iter().enumerate() {
            let sym = interner.intern_symbol(&format!("$.{cls}"));
            let found = r_core::env::lookup(heap, caller_env, sym)
                .map(|(_, binding)| binding.value)
                .or_else(|| {
                    base_s3_table.and_then(|tbl| {
                        r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value)
                    })
                });
            if let Some(found_val) = found {
                let method = force_if_promise(heap, interner, found_val)?;
                if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                    let obj_prom = heap.alloc(RObject::Promise {
                        expr: object,
                        env: caller_env,
                        value: object,
                    });
                    let name_val =
                        heap.alloc(RObject::String(vec![interner.intern_string(&wanted)]));
                    let name_prom = heap.alloc(RObject::Promise {
                        expr: name_val,
                        env: caller_env,
                        value: name_val,
                    });
                    let tail = heap.alloc(RObject::Pairlist {
                        car: name_prom,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    let call_args = heap.alloc(RObject::Pairlist {
                        car: obj_prom,
                        cdr: tail,
                        tag: ValueId::NIL,
                    });
                    let remaining = classes[index + 1..].to_vec();
                    heap.eval
                        .s3_dispatch
                        .push(("$".to_string(), object, remaining));
                    let res = dispatch::s3_apply_args_named(
                        heap,
                        interner,
                        method,
                        call_args,
                        caller_env,
                        Some(sym),
                    );
                    heap.eval.s3_dispatch.pop();
                    return res;
                }
            }
        }
    }
    if heap.is_dots(object) {
        return Err(EvalError::TypeError("object of type '...' is not subsettable").into());
    }
    // Language and pairlist objects extract through their tagged spine
    // exactly as GNU's pairlist-rooted `$` — the tagged cell's car answers.
    let pairlist_root = match heap.object(object) {
        Some(RObject::Language { cdr, .. }) => Some(*cdr),
        Some(RObject::Pairlist { .. }) => Some(object),
        _ => None,
    };
    if let Some(root) = pairlist_root {
        let mut cursor = root;
        let mut prefix = None;
        let mut ambiguous = false;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist {
                    car,
                    cdr: next,
                    tag,
                }) => {
                    let tag_text = match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    };
                    if tag_text == wanted {
                        return Ok(*car);
                    }
                    if !wanted.is_empty()
                        && tag_text.starts_with(wanted.as_str())
                        && prefix.replace((tag_text, *car)).is_some()
                    {
                        ambiguous = true;
                    }
                    cursor = *next;
                }
                _ => break,
            }
        }
        if !ambiguous && let Some((name, value)) = prefix {
            warn_dollar_match(heap, interner, caller_env, object, &wanted, &name)?;
            return Ok(value);
        }
        return Ok(ValueId::NIL);
    }
    // Environments extract frame-only, exactly GNU: no enclosure chain,
    // missing bindings are NULL rather than an error.
    if matches!(heap.object(object), Some(RObject::Environment { .. })) {
        let sym = interner.intern_symbol(&wanted);
        return match r_core::env::lookup_in_frame(heap, object, sym) {
            Some(binding) => extracted_binding(heap, interner, binding, caller_env),
            None => Ok(ValueId::NIL),
        };
    }
    // GNU's atomic rejection exactly: the dollar operator is invalid for
    // atomic vectors regardless of names — only recursive objects extract.
    match heap.object(object) {
        Some(RObject::Real(_))
        | Some(RObject::Integer(_))
        | Some(RObject::Logical(_))
        | Some(RObject::String(_))
        | Some(RObject::Complex(_))
        | Some(RObject::Raw(_)) => {
            return Err(EvalError::Condition(
                "$ operator is invalid for atomic vectors".to_string(),
            )
            .into());
        }
        _ => {}
    }
    let names = match get_attrib(heap, interner, object, "names") {
        Some(n) => n,
        // GNU: dollar on a nameless object is NULL, not an error.
        None => return Ok(ValueId::NIL),
    };
    // GNU's matching order for `$`: exact first, then a UNIQUE prefix
    // match — ambiguous prefixes and missing names are NULL.
    let position = match heap.object(names) {
        Some(RObject::String(values)) => {
            let exact = values
                .iter()
                .position(|s| interner.string_text(*s) == wanted);
            match exact {
                Some(p) => Some(p),
                None => {
                    let prefixes: Vec<usize> = values
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            let text = interner.string_text(**s);
                            text.starts_with(wanted.as_str()) && !wanted.is_empty()
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if prefixes.len() == 1 {
                        let index = prefixes[0];
                        let name = interner.string_text(values[index]).to_owned();
                        warn_dollar_match(heap, interner, caller_env, object, &wanted, &name)?;
                        Some(index)
                    } else {
                        None
                    }
                }
            }
        }
        _ => None,
    };
    // GNU discipline: `$` is invalid for atomic vectors — only recursive
    // objects (lists) extract by dollar. Atomic named access goes through
    // `[` with character indices, a separate slice.
    match heap.object(object) {
        Some(RObject::List(items)) => {
            let position = match position {
                Some(p) => p,
                None => return Ok(ValueId::NIL),
            };
            if position >= items.len() {
                return Ok(ValueId::NIL);
            }
            Ok(items[position])
        }
        _ => Err(EvalError::TypeError("$ operator is invalid for atomic vectors").into()),
    }
}

/// `$<-(x, name, value)` — GNU's split discipline: environments are
/// reference semantics, the binding defines in place and the same object
/// returns; lists are copy-on-write value semantics exactly like vector
/// replacement — the element replaces or appends with the names attribute
/// extended.
pub fn dollar_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The name operand arrives UNEVALUATED as a symbol exactly as `$` —
    // evaluate operands selectively: object and value yes, name no.
    let raw = raw_args(heap, args);
    if raw.len() < 3 {
        return Err(EvalError::TypeError("$<- requires object, name, value").into());
    }
    let object = eval(heap, interner, raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let name = match heap.object(raw[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        _ => {
            // Evaluated form: a one-element character vector.
            let evaluated = eval(heap, interner, raw[1], caller_env)?;
            let evaluated = force_if_promise(heap, interner, evaluated)?;
            match heap.object(evaluated) {
                Some(RObject::String(values)) if !values.is_empty() => {
                    interner.string_text(values[0]).to_string()
                }
                _ => return Err(EvalError::TypeError("$<- name must be symbol or string").into()),
            }
        }
    };
    let value = eval(heap, interner, raw[2], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    let name_val = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
    if let Some(class_attr) = get_attrib(heap, interner, object, "class") {
        let classes = string_vec(heap, interner, class_attr);
        let base_s3_table = heap.packages.base_namespace_id.and_then(|base_ns| {
            let tbl_sym = interner.intern_symbol(".__S3MethodsTable__.");
            r_core::env::lookup_in_frame(heap, base_ns, tbl_sym).map(|b| b.value)
        });
        for (index, cls) in classes.iter().enumerate() {
            let sym = interner.intern_symbol(&format!("$<-.{cls}"));
            let found = r_core::env::lookup(heap, caller_env, sym)
                .map(|(_, binding)| binding.value)
                .or_else(|| {
                    base_s3_table.and_then(|tbl| {
                        r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value)
                    })
                });
            if let Some(found_val) = found {
                let method = force_if_promise(heap, interner, found_val)?;
                if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                    let obj_prom = heap.alloc(RObject::Promise {
                        expr: object,
                        env: caller_env,
                        value: object,
                    });
                    let name_prom = heap.alloc(RObject::Promise {
                        expr: name_val,
                        env: caller_env,
                        value: name_val,
                    });
                    let val_prom = heap.alloc(RObject::Promise {
                        expr: value,
                        env: caller_env,
                        value,
                    });
                    let val_sym = interner.intern_symbol("value");
                    let val_tag = heap.alloc(RObject::Symbol {
                        name: val_sym,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    });
                    let node3 = heap.alloc(RObject::Pairlist {
                        car: val_prom,
                        cdr: ValueId::NIL,
                        tag: val_tag,
                    });
                    let node2 = heap.alloc(RObject::Pairlist {
                        car: name_prom,
                        cdr: node3,
                        tag: ValueId::NIL,
                    });
                    let call_args = heap.alloc(RObject::Pairlist {
                        car: obj_prom,
                        cdr: node2,
                        tag: ValueId::NIL,
                    });
                    let remaining = classes[index + 1..].to_vec();
                    heap.eval
                        .s3_dispatch
                        .push(("$<-".to_string(), object, remaining));
                    let res = dispatch::s3_apply_args_named(
                        heap,
                        interner,
                        method,
                        call_args,
                        caller_env,
                        Some(sym),
                    );
                    heap.eval.s3_dispatch.pop();
                    return res;
                }
            }
        }
    }
    // GNU's data.frame column discipline exactly — the replacement
    // recycles to the frame's row count or rejects with GNU's row error;
    // plain lists pass through untouched.
    let value = if let Some((nr, _)) = data_frame_shape(heap, interner, object) {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        prepare_df_column(heap, interner, value, nr, caller_env)?
    } else {
        value
    };
    match heap.object(object) {
        Some(RObject::Environment { .. }) => {
            let sym = interner.intern_symbol(&name);
            // GNU: writes through `$<-` fire active bindings exactly as the
            // arrow operator does — the closure receives the value and the
            // binding itself is untouched. Locks fire first.
            if let Some(existing) = r_core::env::lookup_in_frame(heap, object, sym) {
                if existing.locked {
                    return Err(EvalError::Condition(format!(
                        "cannot change value of locked binding for '{}'",
                        name
                    ))
                    .into());
                }
                if existing.active {
                    invoke_active_write(heap, interner, existing.value, value, caller_env)?;
                    return Ok(object);
                }
            }
            r_core::env::define(heap, object, sym, value).map_err(|error| {
                RSignal::Error(EvalError::Condition(
                    error.message(interner.symbol_name(sym)),
                ))
            })?;
            Ok(object)
        }
        Some(RObject::Expression(items)) => {
            // EXPRSXP names live in the ordinary names attribute, but the
            // container type is preserved through element assignment.
            let items = items.clone();
            let existing_names: Vec<String> = match get_attrib(heap, interner, object, "names")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(entries)) => Some(
                        entries
                            .iter()
                            .map(|e| interner.string_text(*e).to_string())
                            .collect(),
                    ),
                    _ => None,
                }) {
                Some(n) => n,
                None => vec![String::new(); items.len()],
            };
            let mut new_items = items;
            let mut new_names = existing_names;
            if new_names.len() < new_items.len() {
                new_names.resize(new_items.len(), String::new());
            }
            let removal = value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil));
            match new_names.iter().position(|n| n == &name) {
                Some(position) => {
                    if removal {
                        new_items.remove(position);
                        new_names.remove(position);
                    } else {
                        new_items[position] = value;
                    }
                }
                None => {
                    if !removal {
                        new_items.push(value);
                        new_names.push(name);
                    }
                }
            }
            let mut result = heap.alloc(RObject::Expression(new_items));
            let interned: Vec<r_core::intern::InternedStr> = new_names
                .iter()
                .map(|n| interner.intern_string(n))
                .collect();
            let names_vec = heap.alloc(RObject::String(interned));
            result = copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from)?;
            Ok(result)
        }
        Some(RObject::List(items)) => {
            let items = items.clone();
            let existing_names: Vec<String> = match get_attrib(heap, interner, object, "names")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(entries)) => Some(
                        entries
                            .iter()
                            .map(|e| interner.string_text(*e).to_string())
                            .collect(),
                    ),
                    _ => None,
                }) {
                Some(n) => n,
                None => vec![String::new(); items.len()],
            };
            let mut new_items = items;
            let mut new_names = existing_names;
            if new_names.len() < new_items.len() {
                new_names.resize(new_items.len(), String::new());
            }
            // GNU's removal semantics exactly: assigning NULL deletes the
            // element rather than storing the null object.
            let removal = value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil));
            match new_names.iter().position(|n| n == &name) {
                Some(position) => {
                    if removal {
                        new_items.remove(position);
                        new_names.remove(position);
                    } else {
                        new_items[position] = value;
                    }
                }
                None => {
                    if !removal {
                        new_items.push(value);
                        new_names.push(name);
                    }
                }
            }
            let mut result = heap.alloc(RObject::List(new_items));
            let interned: Vec<r_core::intern::InternedStr> = new_names
                .iter()
                .map(|n| interner.intern_string(n))
                .collect();
            let names_vec = heap.alloc(RObject::String(interned));
            result = copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from)?;
            // GNU's attribute preservation exactly — the rest of the
            // object's attribute chain (class, row.names, every user
            // attribute) rides the rebuilt list unchanged.
            let attrib = heap
                .get(object)
                .map(|slot| slot.attrib)
                .unwrap_or(ValueId::NIL);
            let mut chain: Vec<(String, ValueId)> = Vec::new();
            let mut acursor = attrib;
            let mut aseen = std::collections::HashSet::new();
            while acursor != ValueId::NIL && aseen.insert(acursor) {
                match heap.object(acursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => {
                        if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                            chain.push((interner.symbol_name(*name).to_string(), *car));
                        }
                        acursor = *cdr;
                    }
                    _ => break,
                }
            }
            for (aname, avalue) in chain {
                if aname == "names" {
                    continue;
                }
                result = copy_with_attrib(heap, interner, result, &aname, avalue)
                    .map_err(RSignal::from)?;
            }
            Ok(result)
        }
        // GNU's language behavior exactly — a call answers as its
        // pairlist arrangement, the tagged argument replacing in place,
        // an untagged or absent name appending, NULL removing exactly as
        // the list arrangement arranges.
        Some(RObject::Language { car, cdr, .. }) => {
            let (car, cdr) = (*car, *cdr);
            let name_sym = interner.intern_symbol(&name);
            let removal = value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil));
            let mut cells = collect_pairlist_cells(heap, cdr);
            let mut replaced = false;
            for cell in cells.iter_mut() {
                let tag_name = match heap.object(cell.1) {
                    Some(RObject::Symbol { name: tn, .. }) => Some(*tn),
                    _ => None,
                };
                if tag_name == Some(name_sym) {
                    replaced = true;
                    if removal {
                        cell.2 = false;
                    } else {
                        cell.0 = value;
                    }
                }
            }
            cells.retain(|c| c.2);
            if !replaced && !removal {
                cells.push((value, name_sym_obj(heap, interner, name_sym), true));
            }
            let mut newcdr = ValueId::NIL;
            for (cval, ctag, _) in cells.iter().rev() {
                newcdr = heap.alloc(RObject::Pairlist {
                    car: *cval,
                    cdr: newcdr,
                    tag: *ctag,
                });
            }
            let result = heap.alloc(RObject::Language {
                car,
                cdr: newcdr,
                tag: ValueId::NIL,
            });
            Ok(result)
        }
        Some(RObject::Pairlist { .. }) => {
            let name_sym = interner.intern_symbol(&name);
            let removal = value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil));
            let mut cells = collect_pairlist_cells(heap, object);
            let mut replaced = false;
            for cell in cells.iter_mut() {
                let tag_name = match heap.object(cell.1) {
                    Some(RObject::Symbol { name: tn, .. }) => Some(*tn),
                    _ => None,
                };
                if tag_name == Some(name_sym) {
                    replaced = true;
                    if removal {
                        cell.2 = false;
                    } else {
                        cell.0 = value;
                    }
                }
            }
            cells.retain(|c| c.2);
            if !replaced && !removal {
                cells.push((value, name_sym_obj(heap, interner, name_sym), true));
            }
            let mut newlist = ValueId::NIL;
            for (cval, ctag, _) in cells.iter().rev() {
                newlist = heap.alloc(RObject::Pairlist {
                    car: *cval,
                    cdr: newlist,
                    tag: *ctag,
                });
            }
            Ok(newlist)
        }
        // GNU's NULL promotion exactly: assigning into the null object
        // materializes a fresh list carrying the single named element.
        _ if object == ValueId::NIL || matches!(heap.object(object), None | Some(RObject::Nil)) => {
            let result = heap.alloc(RObject::List(vec![value]));
            let names_vec = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
            copy_with_attrib(heap, interner, result, "names", names_vec).map_err(RSignal::from)
        }
        _ => Err(EvalError::TypeError("$<- requires environment or list").into()),
    }
}
