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
    // Language objects carry names as node tags exactly as GNU. Ordinary
    // parsed calls leave the head untagged, but subsetting can promote an
    // argument into the head position with its tag intact; `names<-` can
    // tag the head directly as well. When every tag is empty the names
    // attribute is absent rather than a vector of empty strings.
    if let Some(RObject::Language { cdr, tag, .. }) = heap.object(operands[0]).cloned() {
        let mut texts: Vec<String> = Vec::new();
        let head_text = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        texts.push(head_text);
        let mut cursor = cdr;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                    let text = match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    };
                    texts.push(text);
                    cursor = *next;
                }
                _ => break,
            }
        }
        if texts.iter().all(|text| text.is_empty()) {
            return Ok(ValueId::NIL);
        }
        let out: Vec<r_core::intern::InternedStr> = texts
            .iter()
            .map(|text| interner.intern_string(text))
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    // Pairlists carry their names as node tags rather than an attribute
    // exactly as GNU's dotted-pair shape.
    if matches!(heap.object(operands[0]), Some(RObject::Pairlist { .. })) {
        let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
        let mut cursor = operands[0];
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { tag, cdr, .. }) => {
                    let text = match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    };
                    out.push(interner.intern_string(&text));
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        return Ok(heap.alloc(RObject::String(out)));
    }
    match get_attrib(heap, interner, operands[0], "names") {
        Some(names) => Ok(names),
        None => {
            // GNU's one-dimensional array discipline exactly as attrib.c:
            // absent a names attribute, a vector carrying a single dim
            // reads its dimnames' first component as the names.
            let one_dim = match get_attrib(heap, interner, operands[0], "dim") {
                Some(dim_id) => match heap.object(dim_id) {
                    Some(RObject::Integer(dims)) => dims.len() == 1,
                    _ => false,
                },
                None => false,
            };
            if one_dim
                && let Some(dn) = get_attrib(heap, interner, operands[0], "dimnames")
                && let Some(RObject::List(items)) = heap.object(dn)
                && let Some(first) = items.first()
            {
                return Ok(*first);
            }
            Ok(ValueId::NIL)
        }
    }
}

fn names_target_length(heap: &Heap, obj: ValueId) -> usize {
    if let Some(length) = vector_length(heap, obj) {
        return length;
    }
    let mut count = 0usize;
    let mut cursor = obj;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { cdr, .. }) => {
                count += 1;
                cursor = *cdr;
            }
            Some(RObject::Language { cdr, .. }) => {
                count += 1;
                cursor = *cdr;
                while let Some(RObject::Pairlist { cdr: next, .. }) = heap.object(cursor) {
                    count += 1;
                    cursor = *next;
                }
                break;
            }
            _ => break,
        }
    }
    count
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
    let mut entries: Vec<r_core::intern::InternedStr> = match heap.object(value) {
        Some(RObject::String(values)) => values.clone(),
        _ => Vec::new(),
    };
    let na = interner.intern_string("\0NA");
    entries.resize(target_len, na);
    Ok(heap.alloc(RObject::String(entries)))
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
    let mut cells = Vec::new();
    let mut cursor = value;
    for _ in 0..target_len.min(100_000) {
        if cursor == ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => {
                cells.push(*car);
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let mut out = Vec::new();
    for cell in cells {
        let len = vector_length(heap, cell);
        if len.is_none() || len.is_some_and(|n| n > 1) {
            return Err(EvalError::Condition(
                "incompatible 'names' argument".to_string(),
            ));
        }
        let coerced = match coerce_character(heap, interner, cell) {
            Ok(coerced) => coerced,
            Err(RSignal::Error(error)) => return Err(error),
            Err(_) => return Err(EvalError::TypeError("invalid names")),
        };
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
    // namesgets allocates the target-sized STRSXP before walking the
    // pairlist: unvisited trailing cells therefore remain R's initial
    // blank strings rather than the NA padding xlengthgets applies to an
    // ordinary short character vector.
    let blank = interner.intern_string("");
    out.resize(target_len, blank);
    Ok(heap.alloc(RObject::String(out)))
}

fn normalize_names_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
    attr_pairlist: bool,
) -> Result<ValueId, EvalError> {
    if value == ValueId::NIL {
        return Ok(value);
    }
    let target_len = names_target_length(heap, obj);
    let value = if attr_pairlist && matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        attr_pairlist_names_value(heap, interner, value, target_len)?
    } else if !matches!(heap.object(value), Some(RObject::String(_))) {
        match coerce_character(heap, interner, value) {
            Ok(value) => value,
            Err(RSignal::Error(error)) => return Err(error),
            Err(_) => return Err(EvalError::TypeError("invalid names")),
        }
    } else {
        value
    };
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
    // GNU's language-object names exactly: the call's node tags carry the
    // names — assignment rewrites the pairlist tags in place, including the
    // head node's tag. The head tag has no rendering effect in a normal
    // call, but it is observable through names() and survives subsetting.
    if value != ValueId::NIL
        && let Some(RObject::Language { car, cdr, .. }) = heap.object(obj).cloned()
    {
        let names_vec: Vec<String> = match heap.object(value) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        if !names_vec.is_empty() {
            // Collect the argument cells in order.
            let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
            let mut cursor = cdr;
            for _ in 0..10_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr: next, .. }) => {
                        cells.push((*car, *next));
                        cursor = *next;
                    }
                    _ => break,
                }
            }
            // Rebuild the chain with tags assigned positionally exactly as
            // GNU — names[1] tags the head node and argument positions read
            // names shifted by one. Missing or NA entries are untagged.
            let tag_for = |heap: &mut Heap, interner: &mut SymbolInterner, position: usize| {
                let name = names_vec.get(position).map_or("", String::as_str);
                if name.is_empty() || name == "\0NA" {
                    ValueId::NIL
                } else {
                    let sym = interner.intern_symbol(name);
                    heap.alloc(RObject::Symbol {
                        name: sym,
                        value: ValueId::UNBOUND,
                        internal: ValueId::NIL,
                    })
                }
            };
            let mut chain = ValueId::NIL;
            for (pos, (cell_car, cell_next)) in cells.iter().enumerate().rev() {
                let _ = cell_next;
                let cell_tag = tag_for(heap, interner, pos + 1);
                chain = heap.alloc(RObject::Pairlist {
                    car: *cell_car,
                    cdr: chain,
                    tag: cell_tag,
                });
            }
            let head_tag = tag_for(heap, interner, 0);
            let rebuilt = heap.alloc(RObject::Language {
                car,
                cdr: chain,
                tag: head_tag,
            });
            return Ok(rebuilt);
        }
    }
    copy_with_attrib(heap, interner, obj, "names", value)
}

/// attr(x, "names") <- value follows GNU's lower-level namesgets path:
/// pairlists are consumed cellwise rather than through the direct
/// names<- generic's whole-object as.character conversion.
pub fn names_attr_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    let value = normalize_names_value(heap, interner, obj, value, true)?;
    copy_with_attrib(heap, interner, obj, "names", value)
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
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 2)?;
    names_assign_core(heap, interner, operands[0], operands[1]).map_err(RSignal::from)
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

fn squote_joined(heap: &Heap, interner: &mut SymbolInterner, names: &[String]) -> String {
    let (before, after) = squote_marks(heap, interner);
    names
        .iter()
        .map(|name| format!("{before}{name}{after}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `structure(x, ...)`: every tagged argument attaches as the attribute of
/// its name — GNU's attribute-attachment interface exactly. Copy-on-write
/// discipline as with all attribute mutation.
pub fn structure_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut tagged: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                tagged.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut object = match positional.first() {
        Some(v) => *v,
        None => return Err(EvalError::TypeError("structure requires input").into()),
    };
    // GNU's special-name discipline exactly as structure.R: the dotted
    // spellings map onto their attribute replacements with a deprecation
    // warning classed deprecatedWarning.
    let specials = [".Dim", ".Dimnames", ".Names", ".Tsp", ".Label"];
    let replace = ["dim", "dimnames", "names", "tsp", "levels"];
    let mut renamed: Vec<(String, ValueId)> = Vec::new();
    let mut hit_specials: Vec<String> = Vec::new();
    let mut hit_replacements: Vec<String> = Vec::new();
    for (name, value) in tagged.into_iter() {
        match specials.iter().position(|sp| *sp == name) {
            Some(index) => {
                hit_specials.push(name);
                hit_replacements.push(replace[index].to_string());
                renamed.push((replace[index].to_string(), value));
            }
            None => renamed.push((name, value)),
        }
    }
    if !hit_specials.is_empty() {
        let message = format!(
            "Replacing special names {} is deprecated; use {} instead.",
            squote_joined(heap, interner, &hit_specials),
            squote_joined(heap, interner, &hit_replacements)
        );
        signal_deprecated_warning(heap, interner, &message, caller_env)?;
    }
    // Legacy factor representations may provide their integer codes as doubles.
    let adds_factor = renamed
        .iter()
        .find(|(name, _)| name == "class")
        .is_some_and(|(_, class)| {
            string_vec(heap, interner, *class)
                .iter()
                .any(|name| name == "factor")
        });
    if adds_factor && matches!(heap.object(object), Some(RObject::Real(_))) {
        let original = object;
        object = coerce_integer(heap, interner, original, caller_env)?;
        let attributes = heap.get(original).map_or(ValueId::NIL, |slot| slot.attrib);
        if let Some(slot) = heap.get_mut(object) {
            slot.attrib = attributes;
        }
    }
    // copy_with_attrib appends, so forward application leaves the chain
    // in argument order exactly as GNU prints it.
    for (name, value) in renamed.into_iter() {
        object = copy_with_attrib(heap, interner, object, &name, value).map_err(RSignal::from)?;
    }
    Ok(object)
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
    if classes.iter().any(|c| c == "factor") && !matches!(heap.object(x), Some(RObject::Integer(_)))
    {
        return Err(EvalError::Condition(
            "adding class \"factor\" to an invalid object".to_string(),
        )
        .into());
    }
    Ok(value)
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
    let mut operands = eval_args(heap, interner, effective_args, caller_env, 2)?;
    let (attr, coerce_class) = match attr {
        "\0oldClass" => ("class", false),
        "class" => ("class", true),
        other => (other, false),
    };
    if attr == "class" {
        operands[1] = validate_class_value(heap, interner, operands[0], operands[1], coerce_class)?;
    }
    // class<- and oldClass<- both normalize character(0) to removal in
    // GNU; leaving a zero-length attribute behind makes class() itself
    // zero-length instead of the object's implicit class.
    if attr == "class" && vector_length(heap, operands[1]) == Some(0) {
        return copy_with_attrib(heap, interner, operands[0], attr, ValueId::NIL)
            .map_err(RSignal::from);
    }
    // GNU's array dimnames replacement exactly: the value is a list whose
    // length may be short — missing tail elements pad as NULL — but never
    // longer than dim; each non-NULL element coerces as.character, a
    // zero-length element settling as NULL exactly as character(0) does.
    if attr == "dimnames"
        && operands[1] != ValueId::NIL
        && let Some(dim_id) = get_attrib(heap, interner, operands[0], "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
    {
        let Some(RObject::List(items)) = heap.object(operands[1]).cloned() else {
            return Err(EvalError::Condition("'dimnames' must be a list".to_string()).into());
        };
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
        let mut value = heap.alloc(RObject::List(padded));
        // The dimnames list is itself a list object in GNU: its own
        // attribute chain — notably names(dimnames(x)) used by array
        // dimnames labels — survives validation and padding unchanged.
        let mut cursor = heap
            .get(operands[1])
            .map_or(ValueId::NIL, |slot| slot.attrib);
        for _ in 0..10_000 {
            if cursor == ValueId::NIL {
                break;
            }
            let parts = match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
                _ => break,
            };
            if let Some(RObject::Symbol { name, .. }) = heap.object(parts.2) {
                let attr_name = interner.symbol_name(*name).to_string();
                value = copy_with_attrib(heap, interner, value, &attr_name, parts.0)
                    .map_err(RSignal::from)?;
            }
            cursor = parts.1;
        }
        return copy_with_attrib(heap, interner, operands[0], attr, value).map_err(RSignal::from);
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
    copy_with_attrib(heap, interner, operands[0], attr, operands[1]).map_err(RSignal::from)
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
            Some(RObject::Pairlist { .. }) => "pairlist",
            Some(RObject::Language { car, .. }) => match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => match interner.symbol_name(*name) {
                    "if" | "for" | "while" | "=" | "<-" | "(" | "{" => interner.symbol_name(*name),
                    _ => "call",
                },
                _ => "call",
            },
            Some(RObject::External(_)) => "externalptr",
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

/// rownames<-/colnames<-: rebuild the dimnames list with element one/two
/// replaced — constructing the two-element NULL list when absent, exactly
/// GNU's lazy dimnames materialization.
pub fn rowcolnames_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    rows: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // rownames<- on a data.frame writes the row.names attribute rather
    // than manufacturing dimnames; GNU stores character labels here.
    if rows && data_frame_shape(heap, interner, operands[0]).is_some() {
        let value = if matches!(
            heap.object(operands[1]),
            Some(RObject::String(_)) | Some(RObject::Nil)
        ) {
            operands[1]
        } else {
            let texts = strings_of_value(heap, interner, operands[1]).map_err(RSignal::from)?;
            heap.alloc(RObject::String(texts))
        };
        return copy_with_attrib(heap, interner, operands[0], "row.names", value)
            .map_err(RSignal::from);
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
    let index = if rows { 0 } else { 1 };
    let existing = get_attrib(heap, interner, operands[0], "dimnames");
    let mut elements: Vec<ValueId> = match existing {
        Some(id) => match heap.object(id) {
            Some(RObject::List(items)) => {
                let mut v = items.clone();
                while v.len() < 2 {
                    v.push(ValueId::NIL);
                }
                v
            }
            _ => vec![ValueId::NIL, ValueId::NIL],
        },
        None => vec![ValueId::NIL, ValueId::NIL],
    };
    elements[index] = operands[1];
    let list = heap.alloc(RObject::List(elements));
    copy_with_attrib(heap, interner, operands[0], "dimnames", list).map_err(RSignal::from)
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
    let matched = eval_matched_args(heap, interner, args, caller_env, &["x", "which", "value"])?;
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
        return names_attr_assign_core(heap, interner, x, value).map_err(RSignal::from);
    }
    // attr(x, "dim")<- is the same validated integer-coercing reshape as
    // dim<- in GNU, not a raw attribute write.
    if name == "dim" {
        return dim_assign_core(heap, interner, x, value);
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
            let value = if text == "row.names" {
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
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let value = operands[1];
    // GNU's do_attributesgets: the value must be a list (or pairlist) or
    // NULL, every element named, "dim" installed before the rest, and each
    // attribute routed through its validating setter.
    let items: Vec<ValueId> = match heap.object(value) {
        _ if value == ValueId::NIL => Vec::new(),
        Some(RObject::Nil) => Vec::new(),
        Some(RObject::List(items)) => items.clone(),
        _ => {
            return Err(
                EvalError::Condition("attributes must be a list or NULL".to_string()).into(),
            );
        }
    };
    let name_vec: Vec<String> = get_attrib(heap, interner, value, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    if !items.is_empty() && name_vec.is_empty() {
        return Err(EvalError::Condition("attributes must be named".to_string()).into());
    }
    for (index, name) in name_vec.iter().enumerate().take(items.len()) {
        if name.is_empty() || name == "\0NA" {
            return Err(EvalError::Condition(format!(
                "all attributes must have names [{} does not]",
                index + 1
            ))
            .into());
        }
    }
    let mut object = copy_with_attrib(heap, interner, operands[0], "\0clearall", ValueId::NIL)
        .map_err(RSignal::from)?;
    let is_s4_only = matches!(heap.object(object), Some(RObject::S4Object));
    if let Some(slot) = heap.get_mut(object) {
        slot.attrib = ValueId::NIL;
        if !is_s4_only {
            slot.flags.s4 = false;
        }
    }
    let order = name_vec
        .iter()
        .enumerate()
        .take(items.len())
        .filter(|(_, n)| n.as_str() == "dim")
        .chain(
            name_vec
                .iter()
                .enumerate()
                .take(items.len())
                .filter(|(_, n)| n.as_str() != "dim"),
        )
        .map(|(i, n)| (i, n.clone()))
        .collect::<Vec<_>>();
    for (index, name) in order {
        let item = items[index];
        object = match name.as_str() {
            "names" => {
                names_attr_assign_core(heap, interner, object, item).map_err(RSignal::from)?
            }
            "dim" => dim_assign_core(heap, interner, object, item)?,
            "class" => {
                let item = validate_class_value(heap, interner, object, item, false)?;
                if vector_length(heap, item) == Some(0) {
                    object
                } else {
                    copy_with_attrib(heap, interner, object, "class", item)
                        .map_err(RSignal::from)?
                }
            }
            _ => copy_with_attrib(heap, interner, object, &name, item).map_err(RSignal::from)?,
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
    dim_assign_core(heap, interner, operands[0], operands[1])
}

fn dim_assign_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    value: ValueId,
) -> EvalResult {
    // NULL removes the dimension exactly as GNU.
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        let stripped =
            copy_with_attrib(heap, interner, object, "dim", ValueId::NIL).map_err(RSignal::from)?;
        let stripped = copy_with_attrib(heap, interner, stripped, "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
        return Ok(stripped);
    }
    // Coerce the dimension vector — characters truncate through numeric
    // parsing exactly as GNU's integer coercion.
    let raw_dims: Vec<f64> = match heap.object(value) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            vals.iter().map(|v| *v as f64).collect()
        }
        Some(RObject::Real(vals)) => vals.clone(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| {
                interner
                    .string_text(*v)
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(f64::NAN)
            })
            .collect(),
        _ => {
            return Err(EvalError::Condition(
                "invalid second argument, must be vector or NULL".to_string(),
            )
            .into());
        }
    };
    if raw_dims.is_empty() {
        return Err(EvalError::Condition(
            "invalid second argument, must be vector or NULL".to_string(),
        )
        .into());
    }
    if raw_dims.iter().any(|d| d.is_nan()) {
        return Err(EvalError::Condition("the dims contain missing values".to_string()).into());
    }
    if raw_dims.iter().any(|d| *d < 0.0) {
        return Err(EvalError::Condition("the dims contain negative values".to_string()).into());
    }
    let dims: Vec<i64> = raw_dims.iter().map(|d| d.trunc() as i64).collect();
    let length = if matches!(heap.object(object), Some(RObject::Pairlist { .. })) {
        let mut count = 0i64;
        let mut cursor = object;
        while let Some((_, next, _)) = pairlist_parts(heap, cursor) {
            count += 1;
            if next == ValueId::NIL {
                break;
            }
            cursor = next;
        }
        count
    } else {
        vector_length(heap, object).unwrap_or(0) as i64
    };
    let product: i64 = dims.iter().product();
    if product != length {
        return Err(EvalError::Condition(format!(
            "dims [product {}] do not match the length of object [{}]",
            product, length
        ))
        .into());
    }
    // The reshape drops names outright and drops dimnames whenever the
    // new shape disagrees with the old exactly as GNU.
    let mut result =
        copy_with_attrib(heap, interner, object, "names", ValueId::NIL).map_err(RSignal::from)?;
    let dimnames_compat = match get_attrib(heap, interner, object, "dimnames") {
        Some(dn) => {
            // Compatibility: the dimnames list length matches the new dim
            // count and every dimension's label count matches exactly.
            match (heap.object(dn), get_attrib(heap, interner, object, "dim")) {
                (Some(RObject::List(items)), Some(old_dim_id)) => {
                    let old_dims: Vec<i64> = match heap.object(old_dim_id) {
                        Some(RObject::Integer(vals)) => vals.iter().map(|v| *v as i64).collect(),
                        _ => Vec::new(),
                    };
                    items.len() == dims.len() && old_dims == dims
                }
                _ => false,
            }
        }
        None => true,
    };
    if !dimnames_compat {
        result = copy_with_attrib(heap, interner, result, "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
    }
    let mut dim_obj = heap.alloc(RObject::Integer(dims.iter().map(|d| *d as i32).collect()));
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
    let mut classes: Vec<String> = match get_attrib(heap, interner, operands[0], "class") {
        Some(c) => string_vec(heap, interner, c),
        None => Vec::new(),
    };
    if heap.get(operands[0]).is_some_and(|s| s.flags.s4)
        && let Some(first) = classes.first()
        && let Some(cached) = heap.eval.s4_s3_extends.get(first)
    {
        classes = cached.clone();
    }
    if classes.is_empty() {
        // GNU's R_data_class2: the implicit class lattice with the
        // matrix/array prefix and the double/integer + numeric tail.
        classes = dispatch::implicit_class_vector(heap, interner, operands[0]);
    }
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
    // GNU validates the time series parameters: numeric of length
    // three, and frequency and ordering sane — NA and NaN slip
    // through exactly as the oracle documents because their
    // comparisons are never definitively true.
    let numeric_vals: Option<Vec<f64>> = match heap.object(operands[1]) {
        Some(RObject::Real(vals)) => Some(vals.clone()),
        Some(RObject::Integer(vals)) => Some(
            vals.iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect(),
        ),
        _ => None,
    };
    let vals = match numeric_vals {
        Some(v) if v.len() == 3 => v,
        _ => {
            return Err(EvalError::Condition(
                "'tsp' attribute must be numeric of length three".to_string(),
            )
            .into());
        }
    };
    let freq = vals[2];
    let invalid_order = vals[0] > vals[1];
    let invalid_freq = freq < 1.0;
    if invalid_order || invalid_freq {
        let freq_text = if freq.fract() == 0.0 && !freq.is_nan() {
            format!("{}", freq as i64)
        } else {
            r_core::print::format_real(freq)
        };
        return Err(EvalError::Condition(format!(
            "invalid time series parameters specified ({freq_text})"
        ))
        .into());
    }
    let coerced = heap.alloc(RObject::Real(vals));
    copy_with_attrib(heap, interner, operands[0], "tsp", coerced).map_err(RSignal::from)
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
