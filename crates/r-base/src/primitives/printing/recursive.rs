use super::*;

pub(super) struct PrintSettings {
    pub digits: Option<i32>,
    pub quote: bool,
    pub right: bool,
    pub gap: usize,
    pub na: Option<String>,
    pub max: Option<usize>,
    pub width: Option<usize>,
    pub class_blind: bool,
    pub use_source: bool,
    /// Source text selected by print.default's useSource control for the
    /// root closure, kept separate because the scalar formatter has no
    /// useSource parameter.
    pub root_source_text: Option<String>,
    /// User-supplied print arguments rechained by print.default for
    /// recursive S3 dispatch. Missing formal controls are absent here.
    pub forward_args: ValueId,
}

impl PrintSettings {
    fn plain(&self, heap: &mut Heap, names: &mut SymbolInterner, value: ValueId) {
        print_default_render(
            heap,
            names,
            value,
            self.digits,
            self.quote,
            self.right,
            self.gap,
            self.na.clone(),
            self.max,
            self.width,
            self.class_blind,
            self.use_source,
        )
    }
}

fn attributes(heap: &Heap, names: &SymbolInterner, value: ValueId) -> Vec<(String, ValueId)> {
    let mut out = Vec::new();
    let mut cell = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cell) {
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let name = names.symbol_name(*name);
            // GNU's printAttributes never prints source metadata or comments,
            // regardless of useSource: source references are part of the
            // language surface selected by PrintLanguage, not attribute blocks.
            if !matches!(
                name,
                "names" | "dim" | "dimnames" | "comment" | "srcref" | "wholeSrcref" | "srcfile"
            ) && !(is_factor(heap, names, value) && matches!(name, "class" | "levels"))
            {
                out.push((name.to_owned(), car));
            }
        }
        cell = cdr;
    }
    out
}

fn method(
    heap: &Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> Option<ValueId> {
    // S4 detection mirrors isS4's logic exactly: the object bit, the
    // bare S4 object shape, or a class registered in the session's S4
    // class table — an instance whose bit was lost through a copy still
    // answers as S4.
    let object_class = match get_attrib(heap, names, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                names.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    let is_s4 = heap.get(value).is_some_and(|s| s.flags.s4())
        || matches!(heap.object(value), Some(RObject::S4Object))
        || (!object_class.is_empty() && heap.eval.s4_classes.contains_key(&object_class));
    if is_s4 {
        let sym = names.intern_symbol("show");
        if let Some((_, binding)) = r_core::env::lookup(heap, env, sym) {
            return Some(binding.value);
        }
    }
    let classes = get_attrib(heap, names, value, "class")?;
    // Nested values are printed through base's print generic. Registered
    // methods (including non-exported stats::print.formula) live in the
    // generic's method table and need not be visible on the search path.
    let table = heap.packages.base_env_id.and_then(|base| {
        r_core::env::lookup_in_frame(heap, base, names.intern_symbol(".__S3MethodsTable__."))
    });
    for class in string_vec(heap, names, classes) {
        let sym = names.intern_symbol(&format!("print.{class}"));
        if let Some(binding) = table
            .as_ref()
            .and_then(|table| r_core::env::lookup_in_frame(heap, table.value, sym))
        {
            return Some(binding.value);
        }
        if let Some((_, binding)) = r_core::env::lookup(heap, env, sym) {
            return Some(binding.value);
        }
    }
    None
}

fn children(heap: &Heap, names: &SymbolInterner, value: ValueId) -> Vec<(String, ValueId)> {
    if get_attrib(heap, names, value, "dim").is_some() {
        return Vec::new();
    }
    if let Some(RObject::List(items)) = heap.object(value) {
        let labels = get_attrib(heap, names, value, "names")
            .map(|v| string_vec(heap, names, v))
            .unwrap_or_default();
        return items
            .iter()
            .enumerate()
            .map(|(i, v)| (label(i, labels.get(i).map(String::as_str)), *v))
            .collect();
    }
    let mut items = Vec::new();
    let mut cell = value;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cell) {
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(names.symbol_name(*name)),
            _ => None,
        };
        items.push((label(items.len(), name), car));
        cell = cdr;
    }
    items
}
fn label(i: usize, name: Option<&str>) -> String {
    match name {
        None | Some("") => format!("[[{}]]", i + 1),
        Some("\0NA") => "$<NA>".to_owned(),
        Some(name) => format!("${}", r_core::print::deparse_name(name)),
    }
}

// PrintGenericVector translates scalar character cells before max.print
// or quoting. Longer character vectors contribute only a type/length label.
fn has_byte_string_cell(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    let Some(RObject::List(items)) = heap.object(value) else {
        return false;
    };
    if !matches!(get_attrib(heap, names, value, "dim").and_then(|dim| heap.object(dim)),
        Some(RObject::Integer(dims)) if dims.len() > 1)
    {
        return false;
    }
    items.iter().any(|&item| {
        matches!(heap.object(item), Some(RObject::String(v)) if v.len() == 1
            && names.enc_mark(v[0]) == r_core::intern::EncMark::Bytes)
    })
}

fn needs_dispatch(
    heap: &Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
    seen: &mut std::collections::HashSet<ValueId>,
) -> bool {
    if !seen.insert(value) {
        return false;
    }
    if has_byte_string_cell(heap, names, value) {
        // Use the fallible renderer for this branch, so preceding siblings
        // and user-defined print methods still run in their original order.
        return true;
    }
    attributes(heap, names, value)
        .into_iter()
        .chain(children(heap, names, value))
        .any(|(_, v)| {
            method(heap, names, v, env).is_some() || needs_dispatch(heap, names, v, env, seen)
        })
}

pub(super) fn render(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
    settings: &PrintSettings,
) -> Result<(), RSignal> {
    // The scalar formatter prints attributes for vector-like objects, but
    // closures return before the attribute path. Walk those closures here
    // so GNU's printAttributes surface still appears after PrintClosure.
    let closure_attributes = matches!(heap.object(value), Some(RObject::Closure { .. }))
        && !attributes(heap, names, value).is_empty();
    if settings.root_source_text.is_none()
        && !closure_attributes
        && !needs_dispatch(
            heap,
            names,
            value,
            env,
            &mut std::collections::HashSet::new(),
        )
    {
        settings.plain(heap, names, value);
        return Ok(());
    }
    render_node(heap, names, value, env, settings, "", false)
}

fn render_node(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
    settings: &PrintSettings,
    prefix: &str,
    nested: bool,
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    if nested && let Some(fun) = method(heap, names, value, env) {
        let fun = force_if_promise(heap, names, fun)?;
        let is_s4 = heap.get(value).is_some_and(|slot| slot.flags.s4());
        let first = heap.alloc(RObject::Promise {
            expr: value,
            env,
            value,
        });
        // S4 show() always receives only the object. S3 print methods receive
        // exactly the user-supplied arguments print.default rechained; missing
        // formals never materialize as forwarded dots.
        let forward_tail = if is_s4 {
            ValueId::NIL
        } else {
            settings.forward_args
        };
        let args = heap.alloc(RObject::Pairlist {
            car: first,
            cdr: forward_tail,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: fun,
            cdr: args,
            tag: ValueId::NIL,
        });
        eval(heap, names, call, env)?;
        return Ok(());
    }
    if has_byte_string_cell(heap, names, value) {
        return Err(EvalError::TypeError(
            "translating strings with \"bytes\" encoding is not allowed",
        )
        .into());
    }
    let attrs = attributes(heap, names, value);
    for (_, v) in &attrs {
        roots.protect(*v);
    }
    let items = children(heap, names, value);
    if items.is_empty() {
        let mut display = value;
        if !attrs.is_empty() && (nested || settings.root_source_text.is_none()) {
            let slot = heap
                .get(value)
                .ok_or(EvalError::TypeError("invalid object"))?;
            let (body, chain, flags) = (slot.body.clone(), slot.attrib, slot.flags);
            display = heap.alloc(body);
            let detached = heap
                .get_mut(display)
                .ok_or(EvalError::TypeError("invalid object"))?;
            detached.attrib = chain;
            detached.flags = flags;
            for (name, _) in &attrs {
                display = copy_with_attrib(heap, names, display, name, ValueId::NIL)?;
            }
        }
        let source_text = if !nested {
            settings.root_source_text.clone()
        } else if settings.use_source && matches!(heap.object(value), Some(RObject::Closure { .. }))
        {
            r_core::print::closure_source_text(heap, names, value)
        } else {
            None
        };
        if let Some(source_text) = source_text {
            heap.emit(&source_text);
            heap.emit("\n");
            if let Some(line) = r_core::print::closure_bytecode_line(heap, value) {
                heap.emit(&line);
                heap.emit("\n");
            }
            // PrintClosure's environment line is independent of whether
            // PrintLanguage selected the srcref text or the deparsed body.
            if let Some(line) = r_core::print::closure_environment_line(heap, names, value) {
                heap.emit(&line);
                heap.emit("\n");
            }
        } else {
            settings.plain(heap, names, display);
        }
    } else {
        for (label, child) in items {
            let path = format!("{prefix}{label}");
            heap.emit(&path);
            heap.emit("\n");
            render_node(heap, names, child, env, settings, &path, true)?;
            heap.emit("\n");
        }
    }
    for (name, original) in attrs {
        // Clearing the entire attribute chain detaches the tail that this
        // walk already owns. Changes to a still-attached tail remain visible.
        let attr = if heap.get(value).is_some_and(|s| s.attrib == ValueId::NIL) {
            original
        } else if let Some(v) = get_attrib(heap, names, value, &name) {
            v
        } else {
            continue;
        };
        // GNU printAttributes' reset rule exactly — the list path is
        // dropped unless it already names an attribute, its trailing ')'
        // concatenating nested attribute headers alone.
        let base = if prefix.is_empty() || prefix.ends_with(')') {
            prefix
        } else {
            ""
        };
        let path = format!("{base}attr(,\u{22}{name}\u{22})");
        heap.emit(&path);
        heap.emit("\n");
        render_node(heap, names, attr, env, settings, &path, true)?;
    }
    Ok(())
}
