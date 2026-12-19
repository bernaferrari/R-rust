use super::*;

/// Read a binding's value honoring GNU's active-binding semantics: active
/// bindings invoke their stored closure with zero arguments and yield the
/// result; plain bindings force through the promise layer.
pub fn read_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    binding: r_core::object::Binding,
    caller_env: ValueId,
) -> EvalResult {
    if !binding.active {
        return force_if_promise(heap, interner, binding.value);
    }
    match heap.object(binding.value).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = r_core::eval::apply_closure_public(
                heap,
                interner,
                formals,
                body,
                env,
                ValueId::NIL,
                caller_env,
            )?;
            force_if_promise(heap, interner, applied)
        }
        _ => force_if_promise(heap, interner, binding.value),
    }
}

/// Environment extraction exposes the missing argument as the empty
/// symbol. Keep the internal sentinel in the frame for missing() and get().
pub(super) fn extracted_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    binding: r_core::object::Binding,
    caller_env: ValueId,
) -> EvalResult {
    if binding.value == ValueId::MISSING {
        let sym = interner.intern_symbol("");
        return Ok(evaluation::name_sym_obj(heap, interner, sym));
    }
    read_binding(heap, interner, binding, caller_env)
}

/// Active-binding write — invoke the stored closure with the assigned
/// value as its single pre-forced argument, exactly as GNU.
pub fn invoke_active_write(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let forced = heap.alloc(RObject::Promise {
        expr: value,
        env: caller_env,
        value,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => r_core::eval::apply_closure_public(
            heap, interner, formals, body, env, arg_node, caller_env,
        ),
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// GNU reg.finalizer(e, f, onexit): register a closure finalizer through the
/// heap's weak-reference lattice. Keys are environments or external pointers,
/// the flag coerces through asLogical's first element, and registration
/// returns visible NULL exactly as the pinned oracle answers.
pub fn reg_finalizer_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let key = operands[0];
    let finalizer = operands[1];
    if !matches!(
        heap.object(key),
        Some(RObject::Environment { .. }) | Some(RObject::External(_))
    ) {
        return Err(EvalError::Condition(
            "first argument must be environment or external pointer".to_string(),
        )
        .into());
    }
    if !matches!(heap.object(finalizer), Some(RObject::Closure { .. })) {
        return Err(EvalError::Condition("second argument must be a function".to_string()).into());
    }
    // GNU's asLogical coercion of the first element: logical/integer/real
    // coerce, NA of any kind and every non-coercible input errors.
    let on_exit_value = operands[2];
    let flag = match heap.object(on_exit_value) {
        Some(RObject::Logical(vals)) => match vals.first() {
            Some(&v) if v != r_core::object::NA_INTEGER => Some(v != 0),
            _ => None,
        },
        Some(RObject::Integer(vals)) => match vals.first() {
            Some(&v) if v != r_core::object::NA_INTEGER => Some(v != 0),
            _ => None,
        },
        Some(RObject::Real(vals)) => match vals.first() {
            Some(&v) if !v.is_nan() => Some(v != 0.0),
            _ => None,
        },
        _ => None,
    };
    let Some(on_exit) = flag else {
        return Err(
            EvalError::Condition("third argument must be 'TRUE' or 'FALSE'".to_string()).into(),
        );
    };
    heap.alloc(RObject::WeakRef {
        key,
        value: ValueId::NIL,
        finalizer,
        on_exit,
    });
    Ok(ValueId::NIL)
}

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

/// `.Internal(ls(envir, all.names, sorted))` — binding names of one
/// already-resolved environment frame. GNU's user-facing closure owns the
/// name/pos bridge and regex filtering; this internal entry only enumerates,
/// hides dot-prefixed bindings unless requested, and optionally sorts.
pub fn ls_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    all_names: bool,
    sorted: bool,
) -> EvalResult {
    let mut names: Vec<String> = Vec::new();
    if let Some(RObject::Environment { frame, .. }) = heap.object(env) {
        match frame {
            r_core::object::EnvFrame::Hash(map) => {
                for (sym, binding) in map.gnu_entries(interner) {
                    if binding.value != ValueId::UNBOUND {
                        names.push(interner.symbol_name(sym).to_string());
                    }
                }
            }
            ordered => {
                // GNU's pairlist frames add new cells at the head, so the
                // unsorted scan is newest-first. OrderedBindings stores
                // insertion order for serialization; reverse it here just
                // as env2list's GNU enumeration path does.
                for (sym, binding) in ordered.ordered_bindings().unwrap_or_default().iter().rev() {
                    if binding.value != ValueId::UNBOUND {
                        names.push(interner.symbol_name(*sym).to_string());
                    }
                }
            }
        }
    }
    // GNU never enumerates empty print names (partially unnamed list
    // elements converted to environments are unreachable), and hides
    // dot-prefixed bindings unless all.names=TRUE.
    names.retain(|n| !n.is_empty());
    if !all_names {
        names.retain(|n| !n.starts_with('.'));
    }
    if sorted {
        names.sort();
    }
    let interned: Vec<r_core::intern::InternedStr> =
        names.iter().map(|n| interner.intern_string(n)).collect();
    Ok(heap.alloc(RObject::String(interned)))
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
        // GNU's language lattice exactly — a call answers as its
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

/// `assign(name, value, envir)` — GNU's programmatic define: the name is a
/// character string, the target environment defaults to the caller.
pub fn assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_assign exactly — assign(x, value, envir, inherits)
    // positional: a length-zero or non-string name is the invalid first
    // argument, oversized names warn and ride their first element, a
    // NULL environment is defunct, and inherits=TRUE walks the enclosure
    // chain exactly as GNU's setVar — the first containing frame
    // receiving the binding, the global environment answering when no
    // frame holds it.
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let name_info = match heap.object(operands[0]) {
        Some(RObject::String(values)) if !values.is_empty() => {
            Some((values.len(), interner.string_text(values[0]).to_string()))
        }
        _ => None,
    };
    let (name_count, name) = match name_info {
        Some(pair) => pair,
        None => return Err(EvalError::Condition("invalid first argument".to_string()).into()),
    };
    if name_count > 1 {
        heap.defer_warning((
            "only the first element is used as variable name".to_string(),
            None,
        ));
    }
    if operands[2] == ValueId::NIL {
        return Err(EvalError::Condition("use of NULL environment is defunct".to_string()).into());
    }
    if !matches!(heap.object(operands[2]), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("invalid 'envir' argument".to_string()).into());
    }
    let env = operands[2];
    let inherits = match coerce_logical_scalar(heap, operands[3]) {
        Ok(Some(v)) => v,
        Ok(None) => {
            return Err(EvalError::Condition("invalid 'inherits' argument".to_string()).into());
        }
        Err(e) => return Err(e.into()),
    };
    let sym = interner.intern_symbol(&name);
    if name.is_empty() {
        return Err(
            EvalError::Condition("attempt to use zero-length variable name".to_string()).into(),
        );
    }
    // GNU's assign errors on a locked existing binding exactly as
    // assignment through `<-` does — redefinition is not a loophole.
    let target = if inherits {
        match r_core::env::lookup(heap, env, sym) {
            Some((frame, _)) => frame,
            None => heap.packages.global_env_id.unwrap_or(env),
        }
    } else {
        env
    };
    if r_core::env::binding_is_locked(heap, target, sym) {
        return Err(EvalError::Condition(format!(
            "cannot change value of locked binding for '{}'",
            name
        ))
        .into());
    }
    if let Some(binding) = r_core::env::lookup_in_frame(heap, target, sym)
        && binding.active
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(target);
        roots.protect(binding.value);
        roots.protect(operands[1]);
        invoke_active_write(heap, interner, binding.value, operands[1], caller_env)?;
        heap.eval.visible = false;
        return Ok(operands[1]);
    }
    r_core::env::define(heap, target, sym, operands[1]).map_err(|error| match error {
        r_core::env::EnvError::LockedEnvironment => RSignal::Error(EvalError::Condition(
            "cannot add bindings to a locked environment".to_string(),
        )),
        r_core::env::EnvError::LockedBinding => RSignal::Error(EvalError::Condition(format!(
            "cannot change value of locked binding for '{}'",
            name
        ))),
        r_core::env::EnvError::NotAnEnvironment => {
            RSignal::Error(EvalError::Condition("invalid 'envir' argument".to_string()))
        }
    })?;
    // GNU: assign returns the value invisibly.
    heap.eval.visible = false;
    Ok(operands[1])
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lookup {
    Get,
    Get0,
    Exists,
}

/// The shared internal behind base's get, get0 and exists wrappers.
pub(super) fn lookup_variable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    operation: Lookup,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let arity = if operation == Lookup::Get0 { 5 } else { 4 };
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, arity, &roots)?;
    let sym = match heap.object(values[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(names)) if names.len() > 1 => {
            return Err(EvalError::TypeError("first argument has length > 1").into());
        }
        Some(RObject::String(names))
            if names.len() == 1 && !interner.string_text(names[0]).is_empty() =>
        {
            let name = interner.string_text(names[0]).to_owned();
            interner.intern_symbol(&name)
        }
        _ => return Err(EvalError::TypeError("invalid first argument").into()),
    };
    let mut frame = values[1];
    if frame != ValueId::EMPTY_ENV
        && !matches!(heap.object(frame), Some(RObject::Environment { .. }))
    {
        return Err(EvalError::TypeError("invalid 'envir' argument").into());
    }
    let mode = string_operand(heap, interner, values[2])
        .ok_or(EvalError::TypeError("invalid 'mode' argument"))?;
    let required = match mode.as_str() {
        "integer" | "double" | "numeric" => "numeric",
        "closure" | "special" | "builtin" | "function" => "function",
        "name" => "symbol",
        "call" => "language",
        "any" | "NULL" | "symbol" | "pairlist" | "language" | "environment" | "logical"
        | "complex" | "character" | "list" | "expression" | "raw" | "S4" | "object"
        | "externalptr" | "weakref" | "bytecode" | "promise" | "..." => &mode,
        _ => return Err(EvalError::Condition(format!("invalid 'mode' argument '{mode}'")).into()),
    };
    let inherits = match heap.object(values[3]) {
        Some(RObject::Integer(v) | RObject::Logical(v)) => v
            .first()
            .filter(|n| **n != r_core::object::NA_INTEGER)
            .map(|n| *n != 0),
        Some(RObject::Real(v)) => v.first().filter(|n| !n.is_nan()).map(|n| *n != 0.0),
        _ => None,
    }
    .ok_or(EvalError::TypeError("invalid 'inherits' argument"))?;
    while let Some(RObject::Environment { enclos, .. }) = heap.object(frame) {
        let parent = *enclos;
        if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, sym) {
            if operation == Lookup::Exists && required == "any" {
                return Ok(heap.alloc(RObject::Logical(vec![1])));
            }
            // GNU's get lattice detects the missing-argument sentinel
            // before mode filtering or promise forcing and raises the
            // classed getMissingError introspection depends on; exists()
            // still treats the binding as present.
            if binding.value == ValueId::MISSING && operation != Lookup::Exists {
                let name = interner.symbol_name(sym).to_owned();
                return Err(EvalError::GetMissingArgument(name).into());
            }
            let value = read_binding(heap, interner, binding, frame)?;
            if required == "any" || lookup_mode(heap, value) == required {
                return Ok(if operation == Lookup::Exists {
                    heap.alloc(RObject::Logical(vec![1]))
                } else {
                    value
                });
            }
        }
        if !inherits {
            break;
        }
        frame = parent;
    }
    let name = interner.symbol_name(sym);
    match operation {
        Lookup::Exists => Ok(heap.alloc(RObject::Logical(vec![0]))),
        Lookup::Get0 => Ok(values[4]),
        Lookup::Get if required == "any" => Err(EvalError::UnboundVariable(name.to_owned()).into()),
        Lookup::Get => {
            let message = format!("object '{name}' of mode '{mode}' was not found");
            if r_core::apply::has_condition_handlers(heap) {
                let name = name.to_owned();
                let call = r_core::apply::condition_call(heap, interner);
                let condition = r_core::apply::make_condition(
                    heap,
                    interner,
                    &message,
                    call,
                    &["objectNotFoundError", "error", "condition"],
                    Some((&name, &mode)),
                )?;
                r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
                heap.conditions.error_signaled = true;
            }
            Err(EvalError::Condition(message).into())
        }
    }
}

fn lookup_mode(heap: &Heap, value: ValueId) -> &'static str {
    match heap.object(value) {
        None | Some(RObject::Nil) => "NULL",
        Some(RObject::Real(_) | RObject::Integer(_)) => "numeric",
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            r_core::object::AltrepLogicalType::Logical => "logical",
            r_core::object::AltrepLogicalType::Integer
            | r_core::object::AltrepLogicalType::Real => "numeric",
            _ => "unknown",
        },
        Some(RObject::Primitive(_) | RObject::Closure { .. }) => "function",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => types::type_name(heap, value),
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::String(_)) => "character",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::WeakRef { .. }) => "weakref",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::S4Object) if !heap.get(value).is_some_and(|slot| slot.flags.s4) => "object",
        Some(RObject::S4Object) => "S4",
    }
}

/// find(x, mode, numeric) — the two-element search path the new world
/// models exactly as GNU's user-first ordering: position 1 ".GlobalEnv",
/// position 2 "package:base". The character form returns the environment
/// name; numeric=TRUE returns the position as a named integer.
pub fn find_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (positional, named) = collect_order_args(heap, interner, args, caller_env)?;
    let what = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("find requires an argument"))?;
    let name = string_operand(heap, interner, what).unwrap_or_default();
    let numeric = flag_lookup(heap, &positional, &named, "numeric", usize::MAX)
        .map(|v| logical_or_na(heap, v).unwrap_or(false))
        .unwrap_or(false);
    let mode_filter = flag_lookup(heap, &positional, &named, "mode", usize::MAX)
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "any".to_string());

    let sym = interner.intern_symbol(&name);
    // Walk the chain from the user environment: the first frame holding the
    // binding decides, positions counted in search order exactly as GNU.
    let mut cursor = caller_env;
    let mut position = 0i32;
    let mut found: Option<(i32, ValueId)> = None;
    for _ in 0..100 {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            break;
        }
        position += 1;
        if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym) {
            // The .GlobalEnv self-reference inside base is not a user
            // binding — GNU reports it at its true home exactly like any
            // other base binding.
            found = Some((position, binding.value));
            break;
        }
        cursor = match heap.object(cursor) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => break,
        };
    }
    let empty_result =
        |heap: &mut Heap, interner: &mut SymbolInterner, numeric: bool| -> EvalResult {
            if numeric {
                let result = heap.alloc(RObject::Integer(Vec::new()));
                let names = heap.alloc(RObject::String(Vec::new()));
                copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
            } else {
                Ok(heap.alloc(RObject::String(Vec::new())))
            }
        };
    let (position, value) = match found {
        Some(pair) => pair,
        None => return empty_result(heap, interner, numeric),
    };
    // mode filtering — "function" admits only closures and primitives
    // exactly as GNU's mode test.
    if mode_filter == "function" {
        let is_function = matches!(
            heap.object(value),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        );
        if !is_function {
            return empty_result(heap, interner, numeric);
        }
    }
    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let chain_names = search_path_names(heap, interner, genv);
    let env_name: &str = chain_names
        .get((position - 1).max(0) as usize)
        .map(|s| s.as_str())
        .unwrap_or("package:base");
    if numeric {
        let result = heap.alloc(RObject::Integer(vec![position]));
        let names = heap.alloc(RObject::String(vec![interner.intern_string(env_name)]));
        copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
    } else {
        Ok(heap.alloc(RObject::String(vec![interner.intern_string(env_name)])))
    }
}

fn environment_operand(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<ValueId> {
    if value == ValueId::EMPTY_ENV
        || matches!(heap.object(value), Some(RObject::Environment { .. }))
    {
        return Some(value);
    }
    if !heap.get(value)?.flags.s4 {
        return None;
    }
    let data = get_attrib(heap, interner, value, ".xData")?;
    (data == ValueId::EMPTY_ENV || matches!(heap.object(data), Some(RObject::Environment { .. })))
        .then_some(data)
}

fn check_parent_arity(
    heap: &Heap,
    args: ValueId,
    name: &str,
    expected: usize,
) -> Result<(), RSignal> {
    let count = raw_args(heap, args).len();
    if count != expected {
        let plural = if count == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{count} argument{plural} passed to .Internal({name}) which requires {expected}"
        ))
        .into());
    }
    Ok(())
}

/// parent.env<- — GNU's exact lattice: the target mutates in place so
/// every alias observes the new enclosure, locked modeled namespaces and
/// their imports refusing exactly as builtin.c's protection arranges.
pub fn parent_env_set(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    check_parent_arity(heap, args, "parent.env<-", 2)?;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    if operands[0] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let target = environment_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("argument is not an environment"))?;
    if target == ValueId::EMPTY_ENV {
        return Err(EvalError::Condition(
            "can not set parent of the empty environment".to_string(),
        )
        .into());
    }
    if r_core::env::is_locked(heap, target) {
        if heap
            .packages
            .package_registry
            .values()
            .any(|env| *env == target)
        {
            return Err(EvalError::Condition(
                "can not set the parent environment of a namespace".to_string(),
            )
            .into());
        }
        let imports = heap
            .packages
            .namespace_runtime
            .values()
            .any(|runtime| runtime.imports_env == Some(target));
        if imports
            || (r_core::env::enclosure_of(heap, target) == heap.packages.base_namespace_id
                && environment_name_of(heap, interner, target).starts_with("imports:"))
        {
            return Err(EvalError::Condition(
                "can not set the parent environment of package imports".to_string(),
            )
            .into());
        }
    }
    if operands[1] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let parent = environment_operand(heap, interner, operands[1])
        .ok_or(EvalError::TypeError("'parent' is not an environment"))?;
    // Check the complete proposed chain before changing the target. Do not
    // rely on the bounded search-path display helper for cycle detection.
    let mut seen = std::collections::HashSet::new();
    let mut cursor = parent;
    while cursor != ValueId::EMPTY_ENV {
        if cursor == target || !seen.insert(cursor) {
            return Err(EvalError::TypeError("cycles in parent chains are not allowed").into());
        }
        let Some(next) = r_core::env::enclosure_of(heap, cursor) else {
            break;
        };
        cursor = next;
    }
    if let Some(RObject::Environment { enclos: slot, .. }) = heap.object_mut(target) {
        *slot = parent;
    }
    Ok(operands[0])
}

/// The environment's print name exactly as environmentName arranges.
/// Canonical environments answer their identity names before consulting
/// attributes — a user attribute on .GlobalEnv never renames R_GlobalEnv —
/// while ordinary and attachment environments use their `name` attribute.
pub(crate) fn environment_name_of(heap: &Heap, interner: &SymbolInterner, env: ValueId) -> String {
    if Some(env) == heap.packages.global_env_id {
        return "R_GlobalEnv".to_string();
    }
    if Some(env) == heap.packages.base_env_id {
        return "base".to_string();
    }
    if env == ValueId::EMPTY_ENV {
        return "R_EmptyEnv".to_string();
    }
    if let Some((name, _)) = heap
        .packages
        .package_registry
        .iter()
        .find(|(_, namespace)| **namespace == env)
    {
        return name.clone();
    }
    get_attrib(heap, interner, env, "name")
        .and_then(|n| string_operand(heap, interner, n))
        .unwrap_or_default()
}

/// GNU's list2env binding contract exactly.
pub(super) fn bind_list_to_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    target: ValueId,
) -> EvalResult {
    let items = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("first argument must be a named list").into()),
    };
    let element_names: Vec<String> = get_attrib(heap, interner, x, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    if !items.is_empty() && element_names.len() != items.len() {
        return Err(EvalError::TypeError(
            "names(x) must be a character vector of the same length as x",
        )
        .into());
    }
    for (pos, item) in items.iter().enumerate() {
        let name = element_names.get(pos).cloned().unwrap_or_default();
        if name.is_empty() {
            return Err(EvalError::TypeError("attempt to use zero-length variable name").into());
        }
        let sym = interner.intern_symbol(&name);
        r_core::env::define(heap, target, sym, *item)
            .map_err(|_| EvalError::TypeError("cannot add bindings to a locked environment"))?;
    }
    Ok(target)
}

/// The enclosure chain from the user environment to base — GNU's search
/// path skeleton.
pub fn enclosure_chain(heap: &Heap, start: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    let mut cursor = start;
    for _ in 0..100 {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            break;
        }
        if !matches!(heap.object(cursor), Some(RObject::Environment { .. })) {
            break;
        }
        out.push(cursor);
        cursor = match heap.object(cursor) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => break,
        };
    }
    out
}

/// One environment's search-path name exactly as GNU composes it: the
/// user environment is .GlobalEnv, the chain end package:base, attached
/// environments their name attribute.
pub fn env_search_name(
    heap: &Heap,
    interner: &SymbolInterner,
    env: ValueId,
    genv: ValueId,
    is_base: bool,
) -> String {
    if env == genv {
        return ".GlobalEnv".to_string();
    }
    if let Some(n) =
        get_attrib(heap, interner, env, "name").and_then(|id| string_operand(heap, interner, id))
    {
        return n;
    }
    if is_base {
        return "package:base".to_string();
    }
    String::new()
}

/// The search-path names walking the enclosure chain from the user
/// environment — dynamic exactly as GNU after attach/detach.
pub fn search_path_names(heap: &Heap, interner: &SymbolInterner, genv: ValueId) -> Vec<String> {
    let chain = enclosure_chain(heap, genv);
    let last = chain.len().saturating_sub(1);
    chain
        .iter()
        .enumerate()
        .map(|(i, env)| env_search_name(heap, interner, *env, genv, i == last))
        .collect()
}

pub(super) fn new_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's new.env(hash = TRUE, parent = parent.frame(), size = 29L).
    // hash is not a performance hint here: bucket enumeration order is
    // observable through as.list/env2list, so the frame shape is semantic.
    let mut parent = caller_env;
    let mut hash = true;
    let mut size = 29usize;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let logical_value = |v: ValueId| -> Option<bool> {
            match heap.object(v) {
                Some(RObject::Logical(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Integer(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Real(vals)) => vals.first().map(|x| *x != 0.0 && !x.is_nan()),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("parent") => parent = value,
            Some("hash") => {
                if let Some(v) = logical_value(value) {
                    hash = v;
                }
            }
            Some("size") => {
                size = match heap.object(value) {
                    Some(RObject::Integer(vals)) => {
                        vals.first().copied().unwrap_or(29).max(0) as usize
                    }
                    Some(RObject::Real(vals)) => {
                        vals.first().copied().unwrap_or(29.0).max(0.0) as usize
                    }
                    _ => size,
                };
            }
            _ => match positional {
                1 => {
                    if let Some(v) = logical_value(value) {
                        hash = v;
                    }
                }
                2 => parent = value,
                3 => {
                    size = match heap.object(value) {
                        Some(RObject::Integer(vals)) => {
                            vals.first().copied().unwrap_or(29).max(0) as usize
                        }
                        Some(RObject::Real(vals)) => {
                            vals.first().copied().unwrap_or(29.0).max(0.0) as usize
                        }
                        _ => size,
                    };
                }
                _ => {}
            },
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if hash {
        Ok(r_core::env::new_hashed_environment(heap, parent, size))
    } else {
        Ok(r_core::env::new_environment(heap, parent))
    }
}

pub(super) fn ls_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_ls exactly — .Internal(ls(envir, all.names, sorted)) is a
    // positional three-argument internal entry. The user-facing closure in
    // base/R/attach.R owns name/pos resolution and pattern filtering.
    let raw = raw_args(heap, args);
    if raw.len() != 3 {
        let count = raw.len();
        let message = if count == 1 {
            format!("{count} argument passed to .Internal(ls) which requires 3")
        } else {
            format!("{count} arguments passed to .Internal(ls) which requires 3")
        };
        return Err(EvalError::Condition(message).into());
    }
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    let env = operands[0];
    if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("invalid 'envir' argument".to_string()).into());
    }
    // C-level asLogical is deliberately lenient here: unsupported, empty,
    // and NA inputs become NA_LOGICAL, which do_ls then treats as FALSE.
    let logical_flag = |value: ValueId| -> bool {
        match heap.object(value) {
            Some(RObject::Logical(values)) => values
                .first()
                .is_some_and(|value| *value != 0 && *value != r_core::object::NA_INTEGER),
            Some(RObject::Integer(values)) => values
                .first()
                .is_some_and(|value| *value != 0 && *value != r_core::object::NA_INTEGER),
            Some(RObject::Real(values)) => values
                .first()
                .is_some_and(|value| *value != 0.0 && !value.is_nan()),
            Some(RObject::Complex(values)) => values.first().is_some_and(|value| {
                (value.r != 0.0 || value.i != 0.0) && !value.r.is_nan() && !value.i.is_nan()
            }),
            Some(RObject::String(values)) => values.first().is_some_and(|value| {
                matches!(interner.string_text(*value), "T" | "True" | "TRUE" | "true")
            }),
            Some(RObject::Raw(values)) => values.first().is_some_and(|value| *value != 0),
            _ => false,
        }
    };
    let all_names = logical_flag(operands[1]);
    let sorted = logical_flag(operands[2]);
    ls_primitive(heap, interner, env, all_names, sorted)
}

pub(super) fn env2list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let env = operands[0];
    let logical_at = |idx: usize| match heap.object(operands[idx]) {
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) != 0.0,
        _ => false,
    };
    let all_names = logical_at(1);
    let sorted = logical_at(2);
    let frame_entries: Vec<(r_core::intern::SymId, r_core::object::Binding)> =
        match heap.object(env) {
            Some(RObject::Environment { frame, .. }) => match frame {
                r_core::object::EnvFrame::Hash(map) => map
                    .gnu_entries(interner)
                    .into_iter()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .collect(),
                ordered => ordered
                    .ordered_bindings()
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .map(|(sym, binding)| (*sym, *binding))
                    .collect(),
            },
            _ => {
                return Err(EvalError::TypeError("argument must be an environment").into());
            }
        };
    let mut rows: Vec<(String, r_core::object::Binding)> = frame_entries
        .into_iter()
        .map(|(sym, binding)| (interner.symbol_name(sym).to_string(), binding))
        .filter(|(name, _)| all_names || !name.starts_with('.'))
        .collect();
    if sorted {
        rows.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let mut values = Vec::with_capacity(rows.len());
    let mut names = Vec::with_capacity(rows.len());
    for (name, binding) in rows {
        values.push(read_binding(heap, interner, binding, env)?);
        names.push(interner.intern_string(&name));
    }
    let result = heap.alloc(RObject::List(values));
    if names.is_empty() {
        // GNU deliberately leaves names NULL on the empty environment —
        // even when all.names/sorted were supplied.
        return Ok(result);
    }
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn parent_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    check_parent_arity(heap, args, "parent.env", 1)?;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?;
    let env = environment_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("argument is not an environment"))?;
    if env == ValueId::EMPTY_ENV {
        return Err(EvalError::TypeError("the empty environment has no parent").into());
    }
    r_core::env::enclosure_of(heap, env)
        .ok_or_else(|| EvalError::TypeError("argument is not an environment").into())
}

pub(super) fn as_environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Position and name lookup over the enclosure chain exactly as
    // GNU's search path — position 1 the user environment, the
    // chain end base; character names match .GlobalEnv and
    // package:base.
    let probe = dispatch_or_eval_probe(heap, interner, "as.environment", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
    if matches!(heap.object(operands[0]), Some(RObject::Environment { .. })) {
        return Ok(operands[0]);
    }
    if heap.get(operands[0]).is_some_and(|slot| slot.flags.s4)
        && let Some(xdata) = get_attrib(heap, interner, operands[0], ".xData")
        && matches!(heap.object(xdata), Some(RObject::Environment { .. }))
    {
        return Ok(xdata);
    }
    if matches!(heap.object(operands[0]), Some(RObject::List(_))) {
        let target = r_core::env::new_environment(heap, ValueId::EMPTY_ENV);
        return bind_list_to_env(heap, interner, operands[0], target);
    }
    let chain_root = heap.packages.global_env_id.unwrap_or(caller_env);
    let chain = enclosure_chain(heap, chain_root);
    if let Some(idx) = match heap.object(operands[0]) {
        Some(RObject::Real(v)) => v.first().copied(),
        Some(RObject::Integer(v)) => v.first().map(|x| *x as f64),
        _ => None,
    } {
        // GNU's pos.to.env exactly: minus one answers the
        // environment the innermost closure invocation was
        // evaluated in — the calling frame exactly as the
        // context record carries — positive positions index the
        // search path outward from the global environment.
        if idx == -1.0 {
            if let Some(ctx) = heap.eval.contexts.last() {
                return Ok(ctx.callenv);
            }
            if let Some(genv) = heap.packages.global_env_id {
                return Ok(genv);
            }
            return Ok(chain.first().copied().unwrap_or(caller_env));
        }
        let pos = idx as usize;
        if pos >= 1 && pos <= chain.len() {
            return Ok(chain[pos - 1]);
        }
        return Err(EvalError::TypeError("invalid 'pos' argument").into());
    }
    let name = string_operand(heap, interner, operands[0]).unwrap_or_default();
    match name.as_str() {
        ".GlobalEnv" => Ok(chain.first().copied().unwrap_or(caller_env)),
        "package:base" => Ok(chain.last().copied().unwrap_or(caller_env)),
        _ => {
            let genv = chain.first().copied().unwrap_or(caller_env);
            for env in &chain {
                if env_search_name(heap, interner, *env, genv, false) == name {
                    return Ok(*env);
                }
            }
            // GNU's exact search-list text — the absent item named
            // exactly as do_as_environment arranges.
            Err(
                EvalError::Condition(format!("no item called \"{name}\" on the search list"))
                    .into(),
            )
        }
    }
}

pub(super) fn attach_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Chain insertion exactly as GNU: the environment splices in
    // directly after .GlobalEnv, its enclosure becoming whatever
    // the user environment enclosed before.
    let what_expr = pairlist_parts(heap, args).map(|(car, _, _)| car);
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU attaches lists and data frames by copying the named
    // elements into a fresh environment exactly as list2env.
    let env = match heap.object(operands[0]) {
        Some(RObject::Environment { .. }) => operands[0],
        Some(RObject::List(_)) => {
            let fresh = r_core::env::new_environment(heap, caller_env);
            if let Some(RObject::List(items)) = heap.object(operands[0]) {
                let items = items.clone();
                let names = attrib_names(heap, interner, operands[0]);
                for (index, item) in items.iter().enumerate() {
                    if let Some(text) = names.get(index)
                        && !text.is_empty()
                    {
                        let sym = interner.intern_symbol(text);
                        let _ = r_core::env::define(heap, fresh, sym, *item);
                    }
                }
            }
            fresh
        }
        _ => return Err(EvalError::TypeError("attach requires an environment").into()),
    };
    let mut name = String::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        if let Some(RObject::Symbol { name: tag_sym, .. }) = heap.object(tag)
            && interner.symbol_name(*tag_sym) == "name"
        {
            let v = eval(heap, interner, car, caller_env)?;
            name = string_operand(heap, interner, v).unwrap_or_default();
        }
        cursor = next;
    }
    if name.is_empty()
        && let Some(expr) = what_expr
    {
        // attach's default is deparse1(substitute(what), backtick=FALSE):
        // attach(mtcars) enters the search path as "mtcars" without any
        // explicit name argument.
        name = r_core::print::deparse_with_backtick(heap, interner, expr, false);
    }
    let env = if !name.is_empty() {
        let name_obj = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
        copy_with_attrib(heap, interner, env, "name", name_obj).map_err(RSignal::from)?
    } else {
        env
    };
    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let old_enclos = match heap.object(genv) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => ValueId::EMPTY_ENV,
    };
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(env) {
        *enclos = old_enclos;
    }
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(genv) {
        *enclos = env;
    }
    heap.eval.visible = false;
    Ok(env)
}

pub(super) fn detach_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU detach is the R-level lattice
    // function(name, pos = 2L, ..., character.only = FALSE): a missing name
    // selects pos, a numeric literal name is itself the position, and every
    // other unevaluated name deparses before matching search(). Match the
    // call structurally first so detaching never forces a substituted name.
    let slots = r_core::eval::match_fixed_arguments(
        heap,
        interner,
        args,
        ["name", "pos", "unload", "character.only", "force"],
    )?;
    let mut character_only = false;
    if let Some(expr) = slots[3] {
        let evaluated = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        character_only = first_as_logical(heap, value).unwrap_or(0) != 0;
    }

    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let search_names = search_path_names(heap, interner, genv);
    let mut pos: Option<i32> = None;
    if let Some(name_expr) = slots[0] {
        let name_text = if character_only {
            let evaluated = eval(heap, interner, name_expr, caller_env)?;
            let value = force_if_promise(heap, interner, evaluated)?;
            string_operand(heap, interner, value).unwrap_or_default()
        } else {
            match heap.object(name_expr) {
                Some(RObject::Integer(values)) => {
                    pos = values.first().copied();
                    String::new()
                }
                Some(RObject::Real(values)) => {
                    pos = values.first().map(|v| {
                        if v.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            v.trunc() as i32
                        }
                    });
                    String::new()
                }
                Some(RObject::String(values)) => values
                    .first()
                    .map(|text| interner.string_text(*text).to_string())
                    .unwrap_or_default(),
                _ => r_core::print::deparse_with_backtick(heap, interner, name_expr, false),
            }
        };
        if pos.is_none() {
            pos = search_names
                .iter()
                .position(|candidate| candidate == &name_text)
                .map(|index| index as i32 + 1);
            if pos.is_none() {
                return Err(EvalError::Condition("invalid 'name' argument".to_string()).into());
            }
        }
    }
    if pos.is_none() {
        pos = Some(match slots[1] {
            Some(expr) => {
                let evaluated = eval(heap, interner, expr, caller_env)?;
                let value = force_if_promise(heap, interner, evaluated)?;
                first_as_integer(heap, value)
            }
            None => 2,
        });
    }
    let pos = pos.unwrap_or(2);
    if pos == 1 {
        return Err(EvalError::Condition("invalid 'pos' argument".to_string()).into());
    }
    if pos == r_core::object::NA_INTEGER || pos < 0 || pos as usize > search_names.len() || pos == 0
    {
        return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
    }

    // Chain excision exactly as GNU's internal detach(pos): the selected
    // environment drops out, its predecessor inheriting its enclosure.
    let chain = enclosure_chain(heap, genv);
    let index = pos as usize - 1;
    if index >= chain.len() {
        return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
    }
    let target = chain[index];
    let pred = chain[index - 1];
    unlink_environment(heap, pred, target);
    heap.eval.visible = false;
    Ok(target)
}

pub(super) fn unlink_environment(heap: &mut Heap, pred: ValueId, target: ValueId) {
    let next_enclos = match heap.object(target) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => ValueId::EMPTY_ENV,
    };
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(pred) {
        *enclos = next_enclos;
    }
}

pub(super) fn pos_to_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    as_environment_builtin(heap, interner, args, caller_env)
}

fn binding_symbol(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<r_core::intern::SymId, EvalError> {
    match heap.object(value) {
        Some(RObject::Symbol { name, .. }) => Ok(*name),
        Some(RObject::String(names)) if !names.is_empty() => {
            let name = interner.string_text(names[0]).to_owned();
            if name.is_empty() {
                return Err(EvalError::TypeError(
                    "attempt to use zero-length variable name",
                ));
            }
            Ok(interner.intern_symbol(&name))
        }
        _ => Err(EvalError::TypeError("not a symbol")),
    }
}

pub(super) fn binding_query(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::Condition(format!(
            "no binding for \"{}\"",
            interner.symbol_name(sym)
        ))
        .into());
    };
    if id == PrimitiveId::ACTIVE_BINDING_FUNCTION {
        if !binding.active {
            return Err(EvalError::Condition(format!(
                "no active binding for \"{}\"",
                interner.symbol_name(sym)
            ))
            .into());
        }
        return Ok(binding.value);
    }
    let answer = if id == BINDING_IS_LOCKED {
        binding.locked
    } else {
        binding.active
    };
    Ok(heap.alloc(RObject::Logical(vec![i32::from(answer)])))
}

pub(super) fn lock_binding_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    let name = interner.symbol_name(sym);
    if r_core::env::lookup_in_frame(heap, operands[1], sym).is_none() {
        return Err(EvalError::Condition(format!("no binding for \"{name}\"")).into());
    }
    let result = if id == LOCK_BINDING {
        r_core::env::lock_binding(heap, operands[1], sym)
    } else {
        r_core::env::unlock_binding(heap, operands[1], sym)
    };
    result.map_err(|_| RSignal::Error(EvalError::TypeError("binding operation failed")))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn lock_environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // bindings=TRUE locks every existing binding alongside the
    // frame itself exactly as GNU.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut lock_bindings = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match tname.as_deref() {
            Some("bindings") => lock_bindings = logical_scalar(heap, v),
            _ => positional.push(v),
        }
        cursor = next;
    }
    if positional.len() > 1 {
        lock_bindings = logical_scalar(heap, positional[1]);
    }
    if positional.is_empty() {
        return Err(EvalError::TypeError("lockEnvironment requires an environment").into());
    }
    r_core::env::lock_environment(heap, positional[0])
        .map_err(|_| RSignal::Error(EvalError::TypeError("not an environment")))?;
    if lock_bindings {
        let _ = r_core::env::lock_all_bindings(heap, positional[0]);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn make_active_binding_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU: the closure becomes the binding's value with the active
    // flag — reads invoke it with zero arguments, writes with the
    // assigned value. Locked environments reject installation.
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    if !matches!(
        heap.object(operands[1]),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(EvalError::TypeError("not a function").into());
    }
    if let Some(binding) = r_core::env::lookup_in_frame(heap, operands[2], sym) {
        if !binding.active {
            return Err(EvalError::TypeError("symbol already has a regular binding").into());
        }
        if binding.locked {
            return Err(
                EvalError::TypeError("cannot change active binding if binding is locked").into(),
            );
        }
    } else if r_core::env::is_locked(heap, operands[2]) {
        return Err(EvalError::TypeError("cannot add bindings to a locked environment").into());
    }
    r_core::env::define(heap, operands[2], sym, operands[1])
        .map_err(|_| RSignal::Error(EvalError::TypeError("not an environment")))?;
    r_core::env::mutate_binding_public(heap, operands[2], sym, |b| b.active = true)
        .map_err(|_| RSignal::Error(EvalError::TypeError("active binding install")))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn environment_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Closure environment replacement copies the closure exactly
    // as GNU — formals and body shared, env swapped; every other
    // object carrying the arrangement as the .Environment attribute
    // exactly as formulas arrange.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let env_is_null =
        operands[1] == ValueId::NIL || matches!(heap.object(operands[1]), Some(RObject::Nil));
    let env_is_env = operands[1] == ValueId::EMPTY_ENV
        || matches!(heap.object(operands[1]), Some(RObject::Environment { .. }));
    if !env_is_null && !env_is_env {
        return Err(EvalError::TypeError("replacement object is not an environment").into());
    }
    match heap.object(operands[0]).cloned() {
        Some(RObject::Primitive(_)) => {
            if !env_is_null {
                signal_warning(
                    heap,
                    interner,
                    "setting environment of a primitive is deprecated",
                    caller_env,
                )?;
            }
            Ok(operands[0])
        }
        Some(RObject::Closure { formals, body, .. }) => {
            if env_is_null {
                return Err(EvalError::TypeError("use of NULL environment is defunct").into());
            }
            let (orig_attrib, orig_flags) = heap
                .get(operands[0])
                .map(|s| (s.attrib, s.flags))
                .unwrap_or((ValueId::NIL, Default::default()));
            let result = heap.alloc(RObject::Closure {
                formals,
                body,
                env: operands[1],
            });
            if let Some(slot) = heap.get_mut(result) {
                slot.attrib = orig_attrib;
                slot.flags = orig_flags;
            }
            Ok(result)
        }
        None if operands[0] == ValueId::NIL => {
            if env_is_null {
                Ok(ValueId::NIL)
            } else {
                Err(EvalError::TypeError("attempt to set an attribute on NULL").into())
            }
        }
        Some(RObject::Nil) => {
            if env_is_null {
                Ok(ValueId::NIL)
            } else {
                Err(EvalError::TypeError("attempt to set an attribute on NULL").into())
            }
        }
        Some(_) => copy_with_attrib(heap, interner, operands[0], ".Environment", operands[1])
            .map_err(RSignal::from),
        _ => Err(EvalError::TypeError("environment<- requires a function").into()),
    }
}

pub(super) fn rm_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // base/R/rm.R validates the unevaluated dots before this primitive
    // receives .Internal(remove(list, envir, inherits)).
    check_parent_arity(heap, args, "remove", 3)?;
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    if args[0] == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    let Some(RObject::String(names)) = heap.object(args[0]) else {
        return Err(EvalError::TypeError("invalid first argument").into());
    };
    let names = names.clone();
    if args[1] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let env = environment_operand(heap, interner, args[1])
        .ok_or(EvalError::TypeError("invalid 'envir' argument"))?;
    let flag = if vector_length(heap, args[2]).is_some_and(|n| n > 1) {
        subset::extract_element_at(heap, args[2], 0)?
    } else {
        args[2]
    };
    let inherits = strings::gnu_boolean_scalar(heap, interner, flag)
        .map_err(|_| EvalError::TypeError("invalid 'inherits' argument"))?;
    for name in names {
        let text = interner.string_text(name);
        let text = if text == "\0NA" { "NA" } else { text }.to_string();
        let sym = interner.intern_symbol(&text);
        let mut target = env;
        let mut removed = false;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if target == ValueId::EMPTY_ENV {
                break;
            }
            if Some(target) == heap.packages.base_namespace_id {
                return Err(
                    EvalError::TypeError("cannot remove variables from base namespace").into(),
                );
            }
            if Some(target) == heap.packages.base_env_id {
                return Err(EvalError::TypeError(
                    "cannot remove variables from the base environment",
                )
                .into());
            }
            removed = r_core::env::remove(heap, target, sym).map_err(|err| match err {
                r_core::env::EnvError::LockedEnvironment | r_core::env::EnvError::LockedBinding => {
                    EvalError::TypeError("cannot remove bindings from a locked environment")
                }
                _ => EvalError::TypeError("invalid 'envir' argument"),
            })?;
            if removed || !inherits {
                break;
            }
            target = r_core::env::enclosure_of(heap, target).unwrap_or(ValueId::EMPTY_ENV);
        }
        if !removed {
            signal_warning(
                heap,
                interner,
                &format!("object '{text}' not found"),
                caller_env,
            )?;
        }
    }
    Ok(ValueId::NIL)
}

pub(super) fn environment_name_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = eval_args(heap, interner, args, caller_env, 1)?[0];
    let label = if value == ValueId::EMPTY_ENV {
        "R_EmptyEnv"
    } else if Some(value) == heap.packages.global_env_id {
        "R_GlobalEnv"
    } else if Some(value) == heap.packages.base_env_id
        || Some(value) == heap.packages.base_namespace_id
    {
        "base"
    } else if matches!(heap.object(value), Some(RObject::Environment { .. })) {
        let attr = get_attrib(heap, interner, value, "name");
        if let Some(id) = attr
            && let Some(RObject::String(names)) = heap.object(id)
            && let Some(first) = names.first()
            && interner.string_text(*first).starts_with("package:")
        {
            return Ok(heap.alloc(RObject::String(vec![*first])));
        }
        if packages::is_namespace(heap, interner, value)? {
            if let Some(spec) = packages::namespace_spec(heap, interner, value)?
                && let Some(RObject::String(names)) = heap.object(spec)
            {
                return Ok(heap.alloc(RObject::String(vec![names[0]])));
            }
            if let Some((name, _)) = heap
                .packages
                .package_registry
                .iter()
                .find(|(_, ns)| **ns == value)
            {
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(name)])));
            }
        }
        if let Some(id) = attr {
            return Ok(id);
        }
        ""
    } else {
        ""
    };
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(label)])))
}

pub(super) fn environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // .Internal(environment(fun)) evaluates its operands before the
    // arity check, including surplus expressions supplied by a direct call.
    // Querying a closure's environment does not need ALTREP materialization.
    let raw = raw_args(heap, args);
    let mut v = ValueId::NIL;
    for (index, &arg) in raw.iter().enumerate() {
        if arg == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {} is empty", index + 1)).into());
        }
        let evaluated = eval(heap, interner, arg, caller_env)?;
        v = force_if_promise(heap, interner, evaluated)?;
    }
    if raw.len() != 1 {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to .Internal(environment) which requires 1",
            raw.len()
        ))
        .into());
    }
    // builtin.c::do_envir returns the active context's sysparent. In the
    // ordinary public call this is the caller of the environment wrapper.
    if v == ValueId::NIL || matches!(heap.object(v), Some(RObject::Nil)) {
        return Ok(heap
            .eval
            .contexts
            .last()
            .map_or(caller_env, |ctx| ctx.callenv));
    }
    match heap.object(v) {
        Some(RObject::Closure { env, .. }) => Ok(*env),
        // GNU's formula lattice exactly — the .Environment
        // attribute answering for formulas and terms objects
        // exactly as the birth-frame arrangement arranges;
        // anything else without `.Environment` answers NULL.
        _ => {
            if let Some(ev) = get_attrib(heap, interner, v, ".Environment") {
                return Ok(ev);
            }
            Ok(ValueId::NIL)
        }
    }
}

pub(super) fn import_into_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 4)?;
    let impenv = ops[0];
    let impnames = string_vec(heap, interner, ops[1]);
    let expenv = ops[2];
    let expnames = string_vec(heap, interner, ops[3]);
    if !matches!(heap.object(impenv), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("bad import environment argument".to_string()).into());
    }
    if !matches!(heap.object(expenv), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("bad export environment argument".to_string()).into());
    }
    if impnames.len() != expnames.len() {
        return Err(EvalError::Condition(
            "import and export name vectors must be the same length".into(),
        )
        .into());
    }
    for (imp_name, exp_name) in impnames.iter().zip(expnames.iter()) {
        let exp_sym = interner.intern_symbol(exp_name);
        let imp_sym = interner.intern_symbol(imp_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, expenv, exp_sym) {
            let val = binding.value;
            let _ = r_core::env::define(heap, impenv, imp_sym, val);
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
