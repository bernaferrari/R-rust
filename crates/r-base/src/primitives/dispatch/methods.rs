//! `methods()` introspection builtin scanning the search path, S3 registries, and S4 `.MTable`.

use super::super::*;

pub(in crate::primitives) fn methods_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Mirror GNU's utils::methods scan over the search path: generic.function matches `<generic>.` prefixes, class
    // matches `.\<class\>` suffixes, over every function binding visible
    // in the enclosure chain from the user environment through base.
    // The runtime additionally unions the S3 registry exactly as GNU's
    // registered-method table contributes entries the scan-path listing
    // cannot see.
    let mut generic: Option<String> = None;
    let mut class: Option<String> = None;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        // Character variables name the requested generic. A function
        // symbol instead contributes its spelling, as with substitute().
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let text = match (heap.object(value), heap.object(car)) {
            (Some(RObject::String(_)), _) => string_operand(heap, interner, value),
            (_, Some(RObject::Symbol { name, .. })) => Some(interner.symbol_name(*name).to_owned()),
            _ => None,
        };
        match tag_name.as_deref() {
            Some("generic.function") => generic = text,
            Some("class") => class = text,
            _ if positional == 1 && generic.is_none() => {
                generic = text;
            }
            _ if positional == 2 && class.is_none() => {
                class = text;
            }
            _ => {}
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let matches = |name: &str| -> bool {
        if let Some(cls) = class.as_deref() {
            // GNU's class scan matches the `.class` suffix exactly as the
            // methods-by-class grep arranges.
            name.len() > cls.len() + 1 && name.ends_with(cls) && {
                let idx = name.len() - cls.len() - 1;
                name.as_bytes()[idx] == b'.'
            }
        } else if let Some(g) = generic.as_deref() {
            name.len() > g.len() + 1 && name.starts_with(g) && { name.as_bytes()[g.len()] == b'.' }
        } else {
            false
        }
    };
    let mut found = Vec::new();
    let mut origins = Vec::new();
    // The search-path scan — every environment in the enclosure chain
    // from the user environment, function bindings matching the pattern
    // exactly as GNU's per-environment listing arranges. Bindings still
    // riding as lazy promises count through their unforced object only
    // when the closure already materialized — forcing arbitrary lazy
    // bindings would evaluate package data exactly unlike GNU's scan,
    // which sees the closure objects directly.
    let genv = heap.packages.global_env_id.unwrap_or(caller_env);
    for env in super::super::environment::enclosure_chain(heap, genv) {
        if let Some(RObject::Environment { frame, .. }) = heap.object(env)
            && let Some(bindings) = frame.ordered_bindings()
        {
            for (sym, binding) in bindings {
                let name = interner.symbol_name(*sym).to_string();
                if !matches(&name) {
                    continue;
                }
                let is_function = matches!(
                    heap.object(binding.value),
                    Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
                );
                if is_function && !found.contains(&name) {
                    let origin = if env == genv { ".GlobalEnv" } else { "base" };
                    origins.push((name.clone(), origin.to_string(), true, false));
                    found.push(name);
                }
            }
        }
    }
    // Base has a separate method table outside namespace_runtime.
    // Search-path bindings (e.g. pretty.default) stay visible even
    // when a second registration exists in the base table.
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let base_table = heap
        .packages
        .base_namespace_id
        .and_then(|home| r_core::env::lookup_in_frame(heap, home, table_sym))
        .map(|binding| binding.value);
    let registered_tables: Vec<ValueId> = heap
        .packages
        .namespace_runtime
        .values()
        .filter_map(|runtime| runtime.s3methods_env)
        .chain(base_table)
        .collect();
    for table in registered_tables {
        if let Some(RObject::Environment { frame, .. }) = heap.object(table)
            && let Some(bindings) = frame.ordered_bindings()
        {
            for (sym, _) in bindings {
                let name = interner.symbol_name(*sym).to_string();
                if matches(&name) {
                    let origin = generic
                        .as_deref()
                        .map(|g| format!("registered S3method for {g}"))
                        .unwrap_or_else(|| "registered S3method".to_string());
                    if let Some(existing) = origins
                        .iter_mut()
                        .find(|(candidate, _, _, _)| *candidate == name)
                    {
                        if Some(table) == base_table {
                            continue;
                        }
                        // Namespace internals can leak into rport's enclosure scan
                        // even though GNU's search-path attachment does not expose
                        // them. Registration metadata wins exactly as .S3methods'
                        // rbindSome logic does for non-visible methods.
                        existing.1 = origin;
                        existing.2 = false;
                        existing.3 = false;
                    } else {
                        origins.push((name.clone(), origin, false, false));
                        found.push(name);
                    }
                }
            }
        }
    }

    // methods::.S4methodsForGeneric reads the standard generic's .MTable.
    // Signatures become `<generic>,<signature>-method` rows, visible and
    // attributed to the method definition's environment exactly as GNU.
    if let Some(generic_name) = generic.as_deref() {
        let generic_sym = interner.intern_symbol(generic_name);
        let generic_binding = r_core::env::lookup(heap, caller_env, generic_sym).or_else(|| {
            heap.packages
                .global_env_id
                .and_then(|global| r_core::env::lookup_in_frame(heap, global, generic_sym))
                .map(|binding| (heap.packages.global_env_id.unwrap(), binding))
        });
        if let Some((_, binding)) = generic_binding {
            let generic_value = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure {
                env: generic_env, ..
            }) = heap.object(generic_value)
            {
                let mtable_sym = interner.intern_symbol(".MTable");
                if let Some(mtable_binding) =
                    r_core::env::lookup_in_frame(heap, *generic_env, mtable_sym)
                {
                    let mtable_value = force_if_promise(heap, interner, mtable_binding.value)?;
                    let entries: Vec<(String, ValueId)> =
                        if let Some(RObject::Environment { frame, .. }) = heap.object(mtable_value)
                        {
                            match frame {
                                r_core::object::EnvFrame::Hash(map) => map
                                    .gnu_entries(interner)
                                    .into_iter()
                                    .map(|(sig_sym, method_binding)| {
                                        (
                                            interner.symbol_name(sig_sym).to_string(),
                                            method_binding.value,
                                        )
                                    })
                                    .collect(),
                                _ => frame
                                    .ordered_bindings()
                                    .map(|bindings| {
                                        bindings
                                            .iter()
                                            .map(|(sig_sym, method_binding)| {
                                                (
                                                    interner.symbol_name(*sig_sym).to_string(),
                                                    method_binding.value,
                                                )
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                            }
                        } else {
                            Vec::new()
                        };
                    for (signature, method_value) in entries {
                        let row = format!("{generic_name},{signature}-method");
                        if found.contains(&row) {
                            continue;
                        }
                        let method = force_if_promise(heap, interner, method_value)?;
                        if let Some(RObject::Closure {
                            env: method_env, ..
                        }) = heap.object(method)
                        {
                            let origin = super::super::environment::environment_name_of(
                                heap,
                                interner,
                                *method_env,
                            );
                            origins.push((row.clone(), origin, true, true));
                            found.push(row);
                        }
                    }
                }
            }
        }
    }

    // GNU's C-locale methods ordering is the locale-insensitive alphabetization
    // users observe in methods(): case does not trump letter order, so
    // as.list.data.frame precedes as.list.Date because "data" < "date".
    found.sort_by_key(|name| name.to_ascii_lowercase());

    // GNU methods() answers a classed MethodsFunction character vector,
    // not a bare character vector. print.MethodsFunction (utils' baked
    // closure) reads rownames(info), visibility, and byclass to produce
    // the multi-column noquote layout and the see-'?methods' trailer.
    let n = found.len();
    let visible = heap.alloc(RObject::Logical(
        found
            .iter()
            .map(|name| {
                if origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, _, visible, _)| *visible)
                    .unwrap_or(true)
                {
                    1
                } else {
                    0
                }
            })
            .collect(),
    ));
    let from = heap.alloc(RObject::String(
        found
            .iter()
            .map(|name| {
                let origin = origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, origin, _, _)| origin.as_str())
                    .unwrap_or("base");
                interner.intern_string(origin)
            })
            .collect(),
    ));
    let generic_text = generic.clone().unwrap_or_default();
    let generic_col = heap.alloc(RObject::String(
        (0..n)
            .map(|_| interner.intern_string(&generic_text))
            .collect(),
    ));
    let is_s4 = heap.alloc(RObject::Logical(
        found
            .iter()
            .map(|name| {
                if origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, _, _, is_s4)| *is_s4)
                    .unwrap_or(false)
                {
                    1
                } else {
                    0
                }
            })
            .collect(),
    ));
    let info = crate::primitives::dataframe::build_data_frame(
        heap,
        interner,
        vec![visible, from, generic_col, is_s4],
        vec![
            "visible".into(),
            "from".into(),
            "generic".into(),
            "isS4".into(),
        ],
    )?;
    let rownames = heap.alloc(RObject::String(
        found
            .iter()
            .map(|name| interner.intern_string(name))
            .collect(),
    ));
    let info =
        copy_with_attrib(heap, interner, info, "row.names", rownames).map_err(RSignal::from)?;

    let out: Vec<r_core::intern::InternedStr> =
        found.iter().map(|m| interner.intern_string(m)).collect();
    let result = heap.alloc(RObject::String(out));
    let result = copy_with_attrib(heap, interner, result, "info", info).map_err(RSignal::from)?;
    let byclass = heap.alloc(RObject::Logical(vec![0]));
    let result =
        copy_with_attrib(heap, interner, result, "byclass", byclass).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("MethodsFunction"),
    ]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}
