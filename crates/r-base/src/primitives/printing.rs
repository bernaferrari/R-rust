use super::*;
mod recursive;

/// Prepare escaped fields and their widths before encodeString adds padding.
pub(super) fn encode_string_fields(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let Some(RObject::String(strings)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid 'x' argument").into());
    };
    let quote = match heap.object(operands[1]) {
        Some(RObject::String(quotes)) => quotes
            .first()
            .and_then(|&id| interner.string_text(id).chars().next()),
        _ => None,
    };
    let mut fields = Vec::with_capacity(strings.len());
    let mut widths = Vec::with_capacity(strings.len());
    for &id in strings {
        let (field, width) =
            r_core::print::encode_character_field(interner, id, quote, heap.io.native_encoding);
        fields.push(interner.intern_string(&field));
        widths.push(width as i32);
    }
    let fields = heap.alloc(RObject::String(fields));
    let widths = heap.alloc(RObject::Integer(widths));
    Ok(heap.alloc(RObject::List(vec![fields, widths])))
}

/// GNU's substr<- internal exactly — x/start/stop/value positional. The
/// replacement overwrites at most stop-start+1 characters rather than
/// splicing: a shorter value leaves the remaining original characters in
/// place and a longer one truncates, exactly as substrset arranges.
/// Install one renderer control in the option store, remembering whether
/// it replaced an existing entry. The print renderer is recursive exactly
/// as GNU's PrintValueRec, so the control state rides the same store the
/// session options use for the duration of one render and is restored
/// before returning.
fn install_print_option(heap: &mut Heap, name: &str, value: ValueId) -> Option<(usize, ValueId)> {
    let old = heap
        .eval
        .options
        .iter()
        .position(|(key, _)| key == name)
        .map(|idx| (idx, heap.eval.options[idx].1));
    if let Some((idx, _)) = old {
        heap.eval.options[idx].1 = value;
    } else {
        heap.eval.options.push((name.to_string(), value));
    }
    old
}

fn restore_print_option(heap: &mut Heap, name: &str, old: Option<(usize, ValueId)>) {
    if let Some((idx, value)) = old {
        heap.eval.options[idx].1 = value;
    } else if let Some(idx) = heap.eval.options.iter().rposition(|(key, _)| key == name) {
        heap.eval.options.remove(idx);
    }
}

/// The print default-path renderer shared by the user-facing print
/// primitive and the print.default internal exactly as GNU's single
/// PrintValueRec arrangement: explicit digits/gap/quote thread through the
/// option store because the shared vector lattice reads it, installed only
/// for this one formatting call and restored exactly after.
#[allow(clippy::too_many_arguments)]
pub fn print_default_render(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    digits_override: Option<i32>,
    quote: bool,
    right: bool,
    print_gap: usize,
    na_print: Option<String>,
    max_print: Option<usize>,
    width_override: Option<usize>,
    class_blind: bool,
) {
    let old_digits = heap
        .eval
        .options
        .iter()
        .position(|(name, _)| name == "digits")
        .map(|idx| (idx, heap.eval.options[idx].1));
    if let Some(digits) = digits_override {
        let value = heap.alloc(RObject::Real(vec![digits as f64]));
        install_print_option(heap, "digits", value);
    }
    let gap_value = heap.alloc(RObject::Real(vec![print_gap as f64]));
    let old_print_gap = install_print_option(heap, "print.gap", gap_value);
    let quote_value = heap.alloc(RObject::Logical(vec![if quote { 1 } else { 0 }]));
    let old_print_quote = install_print_option(heap, "print.quote", quote_value);
    let old_na_print = if let Some(text) = na_print {
        let value = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
        Some(install_print_option(heap, "na.print", value))
    } else {
        None
    };
    let old_max_print = if let Some(maximum) = max_print {
        let value = heap.alloc(RObject::Real(vec![maximum as f64]));
        Some(install_print_option(heap, "max.print", value))
    } else {
        None
    };
    let old_width = if let Some(width) = width_override {
        let value = heap.alloc(RObject::Real(vec![width as f64]));
        Some(install_print_option(heap, "width", value))
    } else {
        None
    };
    let blind_value = heap.alloc(RObject::Logical(vec![if class_blind { 1 } else { 0 }]));
    let old_class_blind = install_print_option(heap, "print.class_blind", blind_value);
    let text = r_core::print::format_value_with_array_options(
        heap, interner, source, quote, right, print_gap,
    );
    restore_print_option(heap, "print.class_blind", old_class_blind);
    if let Some(old) = old_width {
        restore_print_option(heap, "width", old);
    }
    if let Some(old) = old_max_print {
        restore_print_option(heap, "max.print", old);
    }
    if let Some(old) = old_na_print {
        restore_print_option(heap, "na.print", old);
    }
    restore_print_option(heap, "print.quote", old_print_quote);
    restore_print_option(heap, "print.gap", old_print_gap);
    if digits_override.is_some() {
        restore_print_option(heap, "digits", old_digits);
    }
    heap.emit(&text);
    heap.emit("\n");
}

/// Whether a print-control pairlist entry carries a real value exactly as
/// do_printdefault's isNull lattice arranges: absent, NULL, and the missing
/// sentinel all count as no-entry, everything else validates.
fn print_entry_present(heap: &Heap, value: ValueId) -> bool {
    value != ValueId::NIL
        && value != ValueId::MISSING
        && !matches!(heap.object(value), Some(RObject::Nil))
}

/// Logical coercion of a print-control operand exactly as do_printdefault's
/// asLogical lattice: NULL, an empty vector, NA, or a non-coercible value
/// answers the invalid-argument error naming the control. Only a genuinely
/// absent internal entry falls back to the documented default.
fn print_control_logical(
    heap: &Heap,
    interner: &SymbolInterner,
    entry: Option<ValueId>,
    control: &str,
) -> Result<Option<bool>, RSignal> {
    let Some(value) = entry else { return Ok(None) };
    if value == ValueId::MISSING {
        return Ok(None);
    }
    let na = r_core::object::NA_INTEGER;
    let logical = match heap.object(value) {
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(na),
        Some(RObject::Integer(vals)) => vals
            .first()
            .map(|v| if *v == na { na } else { i32::from(*v != 0) })
            .unwrap_or(na),
        Some(RObject::Real(vals)) => vals
            .first()
            .map(|x| if x.is_nan() { na } else { i32::from(*x != 0.0) })
            .unwrap_or(na),
        Some(RObject::Complex(vals)) => vals
            .first()
            .map(|x| {
                if x.r.is_nan() || x.i.is_nan() {
                    na
                } else {
                    i32::from(x.r != 0.0 || x.i != 0.0)
                }
            })
            .unwrap_or(na),
        Some(RObject::String(vals)) => vals
            .first()
            .map(|id| match interner.string_text(*id) {
                "\0NA" => na,
                "T" | "True" | "TRUE" | "true" => 1,
                "F" | "False" | "FALSE" | "false" => 0,
                _ => na,
            })
            .unwrap_or(na),
        Some(RObject::Raw(vals)) => vals.first().map(|byte| i32::from(*byte != 0)).unwrap_or(na),
        _ => na,
    };
    if logical == na {
        Err(EvalError::Condition(format!("invalid '{control}' argument")).into())
    } else {
        Ok(Some(logical != 0))
    }
}

/// Rechain print.default's control pairlist exactly as do_printdefault's
/// advancePrintArgs lattice: the eight formal controls are forwarded only
/// when explicitly supplied, while every trailing dots entry is always a
/// user-supplied argument. Entries are copied into fresh cells so recursive
/// dispatch can share the lazy values without mutating the original chain.
fn filtered_print_forward_args(
    heap: &mut Heap,
    control_pairlist: ValueId,
    missings: ValueId,
) -> ValueId {
    let missing_flags: Vec<i32> = match heap.object(missings) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => values.clone(),
        _ => Vec::new(),
    };
    let mut cells = Vec::new();
    let mut cursor = control_pairlist;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut forwarded = ValueId::NIL;
    for (index, (car, tag)) in cells.into_iter().enumerate().rev() {
        let omitted_formal = index < 8 && missing_flags.get(index).copied() == Some(1);
        if omitted_formal {
            continue;
        }
        forwarded = heap.alloc(RObject::Pairlist {
            car,
            cdr: forwarded,
            tag,
        });
    }
    forwarded
}

/// GNU's internal print.default exactly as do_printdefault arranges:
/// .Internal(print.default(x, args, missings)) — args the pairlist the
/// closure built in order (digits, quote, na.print, print.gap, right, max,
/// width, useSource, then any dots extras), missings the logical
/// missingness vector. The validation lattice is exact; formatting shares
/// the print primitive's default-path renderer. na.print substitution,
/// max truncation, and width line-breaking are validated exactly but remain
/// inert in the renderer pending the foreign r-core engine surface — the
/// same behavior the print primitive already exhibits.
pub fn print_default_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let source = operands[0];
    let control_pairlist = operands[1];
    // Read the control entries in pairlist order exactly as GNU relies on.
    let mut entries: Vec<ValueId> = Vec::new();
    let mut cursor = control_pairlist;
    while let Some((car, cdr, _tag)) = pairlist_parts(heap, cursor) {
        entries.push(car);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let entry = |index: usize| -> Option<ValueId> { entries.get(index).copied() };

    // digits: FixupDigits exactly — non-NULL entries coerce to integer,
    // NA or outside 1..=22 erroring with the coerced value printed.
    let mut digits_override: Option<i32> = None;
    if let Some(dval) = entry(0)
        && dval != ValueId::NIL
        && print_entry_present(heap, dval)
    {
        let as_int = printer_integer(heap, interner, dval, caller_env)?;
        if as_int == r_core::object::NA_INTEGER || !(1..=22).contains(&as_int) {
            return Err(EvalError::Condition(format!("invalid printing digits {as_int}")).into());
        }
        digits_override = Some(as_int);
    }

    let quote = print_control_logical(heap, interner, entry(1), "quote")?.unwrap_or(true);

    // na.print: validated exactly — non-NULL entries must be a nonempty
    // character vector, its first element substituting for every missing
    // value in the recursive renderer exactly as R_PrintData arranges.
    let mut na_print: Option<String> = None;
    if let Some(nv) = entry(2)
        && nv != ValueId::NIL
        && print_entry_present(heap, nv)
    {
        let valid = match heap.object(nv) {
            Some(RObject::String(vals)) => !vals.is_empty(),
            _ => false,
        };
        if !valid {
            return Err(
                EvalError::Condition("invalid 'na.print' specification".to_string()).into(),
            );
        }
        na_print = string_operand(heap, interner, nv);
    }

    // print.gap: non-negative integer below 1024 exactly.
    let mut print_gap = 1usize;
    if let Some(gv) = entry(3)
        && gv != ValueId::NIL
        && print_entry_present(heap, gv)
    {
        let gap_int = match heap.object(gv) {
            Some(RObject::Integer(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            Some(RObject::Real(vals)) => vals
                .first()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *x as i32
                    }
                })
                .unwrap_or(r_core::object::NA_INTEGER),
            Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            Some(RObject::String(values)) => values
                .first()
                .and_then(|s| interner.string_text(*s).trim().parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .map_or(r_core::object::NA_INTEGER, |x| x as i32),
            _ => r_core::object::NA_INTEGER,
        };
        if gap_int == r_core::object::NA_INTEGER || gap_int < 0 {
            return Err(
                EvalError::Condition("'gap' must be non-negative integer".to_string()).into(),
            );
        }
        if gap_int > 1024 {
            return Err(
                EvalError::Condition("'print.gap' must be less than 1024".to_string()).into(),
            );
        }
        print_gap = gap_int as usize;
    }

    let right = print_control_logical(heap, interner, entry(4), "right")?.unwrap_or(false);

    // max: validated exactly — NA or negative error.
    let mut max_print: Option<usize> = None;
    if let Some(mv) = entry(5)
        && mv != ValueId::NIL
        && print_entry_present(heap, mv)
    {
        let max_int = match heap.object(mv) {
            Some(RObject::Integer(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            Some(RObject::Real(vals)) => vals
                .first()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *x as i32
                    }
                })
                .unwrap_or(r_core::object::NA_INTEGER),
            Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            _ => r_core::object::NA_INTEGER,
        };
        if max_int == r_core::object::NA_INTEGER || max_int < 0 {
            return Err(EvalError::Condition("invalid 'max' argument".to_string()).into());
        }
        max_print = Some(max_int as usize);
    }

    // width: FixupWidth exactly — NA, below one, or above ten thousand
    // error.
    let mut width_override: Option<usize> = None;
    if let Some(wv) = entry(6)
        && wv != ValueId::NIL
        && print_entry_present(heap, wv)
    {
        let is_character = matches!(heap.object(wv), Some(RObject::String(_)));
        if is_character {
            signal_warning(heap, interner, "NAs introduced by coercion", caller_env)?;
        }
        let width_int = match heap.object(wv) {
            Some(RObject::Integer(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            Some(RObject::Real(vals)) => vals
                .first()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *x as i32
                    }
                })
                .unwrap_or(r_core::object::NA_INTEGER),
            Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(r_core::object::NA_INTEGER)
            }
            _ => r_core::object::NA_INTEGER,
        };
        if width_int == r_core::object::NA_INTEGER || !(10..=10000).contains(&width_int) {
            return Err(EvalError::Condition("invalid printing width".to_string()).into());
        }
        width_override = Some(width_int as usize);
    }

    let use_source = print_control_logical(heap, interner, entry(7), "useSource")?.unwrap_or(true);
    let forward_args = filtered_print_forward_args(heap, control_pairlist, operands[2]);

    let root_source_text =
        if use_source && matches!(heap.object(source), Some(RObject::Closure { .. })) {
            closure_source_text(heap, interner, source)
        } else {
            None
        };
    recursive::render(
        heap,
        interner,
        source,
        caller_env,
        &recursive::PrintSettings {
            digits: digits_override,
            quote,
            right,
            gap: print_gap,
            na: na_print,
            max: max_print,
            width: width_override,
            class_blind: true,
            root_source_text,
            forward_args,
        },
    )?;
    heap.eval.visible = false;
    Ok(source)
}

/// One conversion spec parsed out of a sprintf format string.
/// Positional-then-named operand split exactly as the binary-connection
/// argument collector shapes it.
pub type BinArgs = (Vec<ValueId>, Vec<(String, ValueId)>);

#[derive(Clone)]
pub struct ConvSpec {
    zero_pad: bool,
    plus: bool,
    minus: bool,
    space: bool,
    alt: bool,
    width: usize,
    precision: Option<usize>,
    conversion: char,
    arg_index: Option<usize>,
    width_star: bool,
    precision_star: bool,
    width_arg_index: Option<usize>,
    precision_arg_index: Option<usize>,
    raw: String,
}

/// `sprintf(fmt, ...)`: C-style conversion specs vectorized over recycled
/// inputs — the subset GNU's statistical printing actually exercises:
/// %d/%i integers, %f fixed, %s strings, %g significant, %% literal.
/// GNU's internal S3 genericity exactly — classed objects offer their
/// coercion to the method lattice before the primitive arrangement
/// applies, the class vector walking in order with the default method
/// closing exactly as UseMethod arranges.
pub fn coerce_s3_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    x: ValueId,
    caller_env: ValueId,
) -> Option<ValueId> {
    /// GNU's method lookup is function lookup, not variable lookup: a
    /// non-callable binding of the method name is skipped exactly as
    /// findFunInEnvRange skips it, while lazy registrations force before
    /// their type is inspected.
    fn callable_method(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        value: ValueId,
    ) -> Option<ValueId> {
        let forced = force_if_promise(heap, interner, value).ok()?;
        matches!(
            heap.object(forced),
            Some(RObject::Closure { .. } | RObject::Primitive(_))
        )
        .then_some(forced)
    }

    fn lookup_callable_chain(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        start: ValueId,
        sym: r_core::intern::SymId,
    ) -> Option<ValueId> {
        let mut cursor = start;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
                return None;
            }
            if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym)
                && !binding.active
                && let Some(method) = callable_method(heap, interner, binding.value)
            {
                return Some(method);
            }
            cursor = r_core::env::enclosure_of(heap, cursor)?;
        }
        None
    }

    /// Registered methods live in frame-local `.__S3MethodsTable__.`
    /// environments. HashMap iteration order is not semantic, so consult the
    /// base generic home first, then GNU's default package load order, then
    /// every remaining registered namespace in deterministic name order.
    fn registered_namespaces(heap: &Heap) -> Vec<ValueId> {
        let mut names = Vec::new();
        names.push("base".to_string());
        for name in [
            "stats",
            "graphics",
            "grDevices",
            "utils",
            "datasets",
            "methods",
        ] {
            if !names.iter().any(|seen| seen == name) {
                names.push(name.to_string());
            }
        }
        for asset in crate::packages::PACKAGE_ASSETS {
            if !names.iter().any(|seen| seen == asset.name) {
                names.push(asset.name.to_string());
            }
        }
        let mut remainder: Vec<String> = heap
            .packages
            .package_registry
            .keys()
            .filter(|name| !names.iter().any(|seen| seen == *name))
            .cloned()
            .collect();
        remainder.sort();
        names.extend(remainder);
        names
            .iter()
            .filter_map(|name| heap.packages.package_registry.get(name).copied())
            .collect()
    }

    let class_attr = get_attrib(heap, interner, x, "class")?;
    let classes = string_vec(heap, interner, class_attr);
    let mut candidates: Vec<String> = classes.iter().map(|c| format!("{generic}.{c}")).collect();
    candidates.push(format!("{generic}.default"));
    for name in candidates {
        let sym = interner.intern_symbol(&name);
        // GNU's R_LookupMethod is not plain lexical lookup: the generic may
        // run inside a base namespace closure (notably through sprintf's
        // .Internal wrapper) while the method itself belongs to the user's
        // workspace. The lookup therefore consults the immediate caller
        // chain, then the global-environment search chain, and finally the
        // registered namespace S3 tables — the workspace-first ordering is
        // also what makes user methods mask package registrations.
        let mut found = lookup_callable_chain(heap, interner, caller_env, sym);
        if found.is_none()
            && let Some(global) = heap.packages.global_env_id
            && global != caller_env
        {
            found = lookup_callable_chain(heap, interner, global, sym);
        }
        if found.is_none() {
            let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
            for namespace in registered_namespaces(heap) {
                let Some(table_binding) = r_core::env::lookup_in_frame(heap, namespace, table_sym)
                else {
                    continue;
                };
                let Some(table) = force_if_promise(heap, interner, table_binding.value).ok() else {
                    continue;
                };
                if let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) {
                    found = callable_method(heap, interner, binding.value);
                    if found.is_some() {
                        break;
                    }
                }
            }
        }
        if let Some(method) = found {
            let _ = method;
            let arg_node = heap.alloc(RObject::Pairlist {
                car: x,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            // GNU's applyMethod arrangement exactly: the visible call
            // head stays the method-name symbol — error attribution
            // deparssing `print.zz(x)` exactly as the oracle arranges.
            let head = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: head,
                cdr: arg_node,
                tag: ValueId::NIL,
            });
            if let Ok(result) = eval(heap, interner, call, caller_env) {
                return force_if_promise(heap, interner, result).ok();
            }
        }
    }
    None
}

pub fn sprintf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Variadic: every argument evaluates — the format first, conversion
    // inputs in order after.
    let raw = raw_args(heap, args);
    let mut operands: Vec<ValueId> = Vec::new();
    for expr in &raw {
        let v = eval(heap, interner, *expr, caller_env)?;
        let forced = force_if_promise(heap, interner, v)?;
        // GNU's pairlist lattice exactly — elements unchaining to the
        // list arrangement exactly as the coercion arranges.
        let converted = if matches!(heap.object(forced), Some(RObject::Pairlist { .. })) {
            let mut items: Vec<ValueId> = Vec::new();
            let mut cursor = forced;
            for _ in 0..100000 {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        items.push(*car);
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            heap.alloc(RObject::List(items))
        } else {
            forced
        };
        operands.push(converted);
    }
    if operands.is_empty() {
        return Err(EvalError::TypeError("sprintf requires a format").into());
    }
    // GNU vectorizes the format itself exactly as the conversion inputs —
    // the output width is the maximum length across all of them.
    use r_core::intern::EncMark;
    let format_ids = match heap.object(operands[0]) {
        Some(RObject::String(values)) => values.clone(),
        _ => return Err(EvalError::TypeError("sprintf format must be character").into()),
    };
    if format_ids
        .iter()
        .any(|id| interner.enc_mark(*id) == EncMark::Bytes)
    {
        return Err(EvalError::TypeError(
            "translating strings with \"bytes\" encoding is not allowed",
        )
        .into());
    }
    let fmts: Vec<_> = format_ids
        .iter()
        .map(|id| interner.utf8_text(*id).into_owned())
        .collect();
    let fmt = fmts.first().cloned().unwrap_or_default();
    let _ = &fmt;
    // The conversion inputs follow the format operand in order. GNU's
    // zero-length discipline: a zero-length format or any zero-length
    // input collapses the whole result to character(0).
    let inputs: Vec<ValueId> = operands[1..].to_vec();
    // GNU's argument validation exactly — direct language and symbol
    // inputs erroring with their position exactly as the arrangement
    // arranges.
    for (k, input) in inputs.iter().enumerate() {
        let type_name = match heap.object(*input) {
            Some(RObject::Language { .. }) => Some("language"),
            Some(RObject::Symbol { .. }) => Some("symbol"),
            _ => None,
        };
        if let Some(t) = type_name {
            return Err(EvalError::Condition(format!(
                "invalid type of argument[{}]: '{}'",
                k + 1,
                t
            ))
            .into());
        }
    }
    let any_zero_input = inputs
        .iter()
        .any(|v| vector_length(heap, *v).unwrap_or(0) == 0);
    if fmts.is_empty() || (!inputs.is_empty() && any_zero_input) {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    // GNU's coercion lattice exactly — classed inputs convert through
    // their S3 methods before anything measures lengths, the conversion
    // spec at the input's cyclic position deciding character against
    // double exactly as sprintf.c arranges. Recycling then measures the
    // coerced widths exactly as GNU recalculates.
    let first_specs: Vec<char> = parse_format_pieces(&fmts[0])
        .iter()
        .filter_map(|piece| piece.as_ref().err().map(|spec| spec.conversion))
        .collect();
    let mut inputs: Vec<ValueId> = inputs;
    if !first_specs.is_empty() {
        for k in 0..inputs.len() {
            let input = inputs[k];
            let classed = get_attrib(heap, interner, input, "class").is_some();
            if !classed {
                continue;
            }
            let conversion = first_specs[k % first_specs.len()];
            let method = match conversion {
                's' => Some("as.character"),
                'd' | 'i' | 'f' | 'g' | 'e' | 'E' | 'G' | 'x' | 'X' | 'o' => Some("as.double"),
                _ => None,
            };
            if let Some(method_name) = method {
                let fun_sym = heap.alloc(RObject::Symbol {
                    name: interner.intern_symbol(method_name),
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                });
                let value = heap.alloc(RObject::Promise {
                    expr: input,
                    env: caller_env,
                    value: input,
                });
                let arg_node = heap.alloc(RObject::Pairlist {
                    car: value,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let call = heap.alloc(RObject::Language {
                    car: fun_sym,
                    cdr: arg_node,
                    tag: ValueId::NIL,
                });
                let coerced = eval(heap, interner, call, caller_env)?;
                inputs[k] = force_if_promise(heap, interner, coerced)?;
            }
        }
    }
    // GNU's numeric conversion lattice exactly — list and expression
    // inputs unsupported exactly as the arrangement arranges, the measure
    // reading the converted shape exactly as sprintf.c arranges.
    if !first_specs.is_empty() {
        for k in 0..inputs.len() {
            let conversion = first_specs[k % first_specs.len()];
            let numericish = matches!(
                conversion,
                'd' | 'i' | 'x' | 'X' | 'o' | 'f' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A'
            );
            if numericish
                && matches!(
                    heap.object(inputs[k]),
                    Some(RObject::List(_)) | Some(RObject::Expression(_))
                )
            {
                return Err(EvalError::TypeError("unsupported type").into());
            }
            // Complex values participate in the floating conversions through
            // their real parts exactly as GNU's coercion lattice; any nonzero
            // imaginary component raises the discard warning once. Integer
            // conversions remain the unsupported-type error.
            if matches!(conversion, 'f' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A')
                && let Some(RObject::Complex(vals)) = heap.object(inputs[k]).cloned()
            {
                if vals.iter().any(|z| z.i != 0.0) {
                    signal_warning(
                        heap,
                        interner,
                        "imaginary parts discarded in coercion",
                        caller_env,
                    )?;
                }
                let real_parts: Vec<f64> = vals.iter().map(|z| z.r).collect();
                inputs[k] = heap.alloc(RObject::Real(real_parts));
            }
        }
    }
    // Coerced inputs re-measure exactly as GNU — a conversion answering
    // zero length collapses the whole result exactly as the zero-length
    // discipline arranges.
    if inputs
        .iter()
        .any(|v| vector_length(heap, *v).unwrap_or(0) == 0)
        && !inputs.is_empty()
    {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    // GNU's recycling discipline exactly — every input width divides the
    // output width or the whole errors exactly as the vector lattice
    // arranges.
    let input_width = inputs
        .iter()
        .map(|v| vector_length(heap, *v).unwrap_or(1))
        .max()
        .unwrap_or(1);
    let out_len = fmts.len().max(input_width).max(1);
    for v in inputs.iter() {
        let len = vector_length(heap, *v).unwrap_or(1).max(1);
        if out_len % len != 0 {
            return Err(
                EvalError::TypeError("arguments cannot be recycled to the same length").into(),
            );
        }
    }
    if fmts.len() > 1 && out_len % fmts.len() != 0 {
        return Err(EvalError::TypeError("arguments cannot be recycled to the same length").into());
    }
    let mut used_inputs = vec![false; inputs.len()];
    let mut results = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let element_fmt = &fmts[i % fmts.len()];
        let mark = if interner.enc_mark(format_ids[i % fmts.len()]) == EncMark::Utf8
            || inputs.iter().any(|input| {
                matches!(heap.object(*input), Some(RObject::String(values))
                    if !values.is_empty() && interner.enc_mark(values[i % values.len()]) == EncMark::Utf8)
            }) { EncMark::Utf8 } else { EncMark::Unknown };
        let pieces = parse_format_pieces(element_fmt);
        let mut text = String::new();
        // Sequential conversion arguments advance independently of explicit
        // positional references exactly as GNU's sprintf lattice arranges:
        // `%1$s %s` therefore reads the first argument twice.
        let mut input_index = 0usize;
        for piece in &pieces {
            match piece {
                Ok(lit) => text.push_str(lit),
                Err(original) => {
                    if original.width_star && original.precision_star {
                        return Err(EvalError::Condition(
                            "at most one asterisk '*' is supported in each conversion specification".to_string(),
                        ).into());
                    }
                    if !matches!(
                        original.conversion,
                        'd' | 'i'
                            | 'o'
                            | 'x'
                            | 'X'
                            | 'f'
                            | 'e'
                            | 'E'
                            | 'g'
                            | 'G'
                            | 'a'
                            | 'A'
                            | 's'
                            | 'n'
                            | 'q'
                    ) {
                        return Err(EvalError::Condition(format!(
                            "unrecognised format specification '{}'",
                            original.raw
                        ))
                        .into());
                    }
                    let mut spec = original.clone();
                    if spec.width_star || spec.precision_star {
                        let explicit = if spec.width_star {
                            spec.width_arg_index
                        } else {
                            spec.precision_arg_index
                        };
                        let star_pos = explicit.map(|n| n.saturating_sub(1)).unwrap_or(input_index);
                        if explicit.is_none() {
                            input_index += 1;
                        }
                        if star_pos >= inputs.len() {
                            return Err(
                                EvalError::Condition("too few arguments".to_string()).into()
                            );
                        }
                        used_inputs[star_pos] = true;
                        let star_input = inputs[star_pos];
                        let star_len = vector_length(heap, star_input).unwrap_or(1).max(1);
                        let star_i = i % star_len;
                        let number = match heap.object(star_input) {
                            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                                vals.get(star_i).and_then(|v| {
                                    if *v == r_core::object::NA_INTEGER {
                                        None
                                    } else {
                                        Some(*v as f64)
                                    }
                                })
                            }
                            Some(RObject::Real(vals)) => vals
                                .get(star_i)
                                .and_then(|v| if v.is_nan() { None } else { Some(*v) }),
                            _ => None,
                        };
                        let Some(number) = number else {
                            return Err(EvalError::Condition(
                                "argument for '*' conversion specification must be a number"
                                    .to_string(),
                            )
                            .into());
                        };
                        if spec.width_star {
                            if number < 0.0 {
                                spec.minus = true;
                                spec.width = (-number) as usize;
                            } else {
                                spec.width = number as usize;
                            }
                        } else if number >= 0.0 {
                            spec.precision = Some(number as usize);
                        } else {
                            spec.precision = None;
                        }
                    }
                    let positional = spec.arg_index.map(|n| n.saturating_sub(1));
                    let input_pos = positional.unwrap_or(input_index);
                    if positional.is_none() {
                        input_index += 1;
                    }
                    if input_pos >= inputs.len() {
                        return Err(EvalError::Condition("too few arguments".to_string()).into());
                    }
                    used_inputs[input_pos] = true;
                    let input = inputs[input_pos];
                    let integer_conversion = matches!(spec.conversion, 'd' | 'i' | 'o' | 'x' | 'X');
                    let numeric_conversion =
                        matches!(spec.conversion, 'f' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A');
                    if spec.conversion != 's'
                        && matches!(heap.object(input), Some(RObject::String(_)))
                    {
                        return Err(EvalError::Condition(format!(
                            "invalid format '{}'; use format %s for character objects",
                            spec.raw
                        ))
                        .into());
                    }
                    if matches!(spec.conversion, 'n' | 'q') {
                        return Err(EvalError::Condition(format!(
                            "invalid format '{}'; use format %f, %e, %g or %a for numeric objects",
                            element_fmt
                        ))
                        .into());
                    }
                    if integer_conversion && let Some(RObject::Real(vals)) = heap.object(input) {
                        // Integral doubles participate in integer conversions
                        // exactly as GNU: finite, precisely integral, and inside
                        // the 32-bit integer lattice. NA_real_ renders NA;
                        // fractional, infinite, NaN, and out-of-range values
                        // reject the conversion rather than truncating.
                        let invalid = vals.iter().any(|v| {
                            if v.to_bits() == r_core::object::NA_REAL_BITS {
                                false
                            } else {
                                !v.is_finite()
                                    || v.fract() != 0.0
                                    || *v < -2147483648.0
                                    || *v > 2147483647.0
                            }
                        });
                        if invalid {
                            return Err(EvalError::Condition(format!(
                                "invalid format '{}'; use format %f, %e, %g or %a for numeric objects", spec.raw
                            )).into());
                        }
                    }
                    if integer_conversion && matches!(heap.object(input), Some(RObject::Complex(_)))
                    {
                        return Err(EvalError::Condition("unsupported type".to_string()).into());
                    }
                    let _ = numeric_conversion;
                    if spec.conversion == 's'
                        && let Some(RObject::String(values)) = heap.object(input)
                        && !values.is_empty()
                    {
                        let sid = values[i % values.len()];
                        if interner.enc_mark(sid) == EncMark::Bytes {
                            return Err(EvalError::TypeError(
                                "translating strings with \"bytes\" encoding is not allowed",
                            )
                            .into());
                        }
                        if mark == EncMark::Utf8
                            && interner.enc_mark(sid) == EncMark::Unknown
                            && heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii
                        {
                            let raw_bytes = interner.string_bytes(sid);
                            if raw_bytes != b"\0NA" && !raw_bytes.is_ascii() {
                                let mut escaped = String::with_capacity(raw_bytes.len());
                                for &b in raw_bytes {
                                    if b < 0x80 {
                                        escaped.push(b as char);
                                    } else {
                                        use std::fmt::Write;
                                        let _ = write!(&mut escaped, "<{b:02x}>");
                                    }
                                }
                                let mut rendered = escaped;
                                if let Some(prec) = spec.precision {
                                    rendered = rendered.chars().take(prec).collect();
                                }
                                if spec.width > rendered.chars().count() {
                                    let pad = " ".repeat(spec.width - rendered.chars().count());
                                    if spec.minus {
                                        rendered.push_str(&pad);
                                    } else {
                                        rendered.insert_str(0, &pad);
                                    }
                                }
                                text.push_str(&rendered);
                                continue;
                            }
                        }
                    }
                    text.push_str(&format_spec(heap, interner, &spec, input, i));
                }
            }
        }
        results.push(interner.intern_string_marked(&text, mark));
    }
    let unused = used_inputs.iter().filter(|used| !**used).count();
    if unused > 0 {
        let message = if unused == 1 {
            format!("one argument not used by format '{}'", fmts[0])
        } else {
            format!("{} arguments not used by format '{}'", unused, fmts[0])
        };
        signal_warning(heap, interner, &message, caller_env)?;
    }
    Ok(heap.alloc(RObject::String(results)))
}

/// Parse one sprintf format string into interleaved literals and
/// conversion specs. The grammar is GNU's printf lattice: optional
/// positional argument, flags, width or one star, precision or one star,
/// and the conversion letter. Invalid and truncated specifications remain
/// as specs carrying their raw text so the evaluation pass can report
/// GNU's unrecognised-format error verbatim.
pub fn parse_format_pieces(fmt: &str) -> Vec<Result<String, ConvSpec>> {
    let chars: Vec<char> = fmt.chars().collect();
    let mut pieces: Vec<Result<String, ConvSpec>> = Vec::new();
    let mut literal = String::new();
    let mut pos = 0usize;
    while pos < chars.len() {
        if chars[pos] != '%' {
            literal.push(chars[pos]);
            pos += 1;
            continue;
        }
        if pos + 1 < chars.len() && chars[pos + 1] == '%' {
            literal.push('%');
            pos += 2;
            continue;
        }
        if !literal.is_empty() {
            pieces.push(Ok(std::mem::take(&mut literal)));
        }
        let start = pos;
        pos += 1;
        let mut arg_index = None;
        let mut digits_start = pos;
        while pos < chars.len() && chars[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos < chars.len() && chars[pos] == '$' && pos > digits_start {
            arg_index = chars[digits_start..pos]
                .iter()
                .collect::<String>()
                .parse::<usize>()
                .ok();
            pos += 1;
        } else {
            pos = digits_start;
        }
        let mut zero_pad = false;
        let mut plus = false;
        let mut minus = false;
        let mut space = false;
        let mut alt = false;
        while pos < chars.len() {
            match chars[pos] {
                '0' => zero_pad = true,
                '+' => plus = true,
                '-' => minus = true,
                ' ' => space = true,
                '#' => alt = true,
                _ => break,
            }
            pos += 1;
        }
        let mut width = 0usize;
        let mut width_star = false;
        let mut width_arg_index = None;
        if pos < chars.len() && chars[pos] == '*' {
            width_star = true;
            pos += 1;
            digits_start = pos;
            while pos < chars.len() && chars[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos < chars.len() && chars[pos] == '$' && pos > digits_start {
                width_arg_index = chars[digits_start..pos]
                    .iter()
                    .collect::<String>()
                    .parse::<usize>()
                    .ok();
                pos += 1;
            }
        } else {
            while pos < chars.len() && chars[pos].is_ascii_digit() {
                width = width * 10 + chars[pos].to_digit(10).unwrap() as usize;
                pos += 1;
            }
        }
        let mut precision = None;
        let mut precision_star = false;
        let mut precision_arg_index = None;
        if pos < chars.len() && chars[pos] == '.' {
            pos += 1;
            if pos < chars.len() && chars[pos] == '*' {
                precision_star = true;
                pos += 1;
                digits_start = pos;
                while pos < chars.len() && chars[pos].is_ascii_digit() {
                    pos += 1;
                }
                if pos < chars.len() && chars[pos] == '$' && pos > digits_start {
                    precision_arg_index = chars[digits_start..pos]
                        .iter()
                        .collect::<String>()
                        .parse::<usize>()
                        .ok();
                    pos += 1;
                }
            } else {
                let mut prec = 0usize;
                while pos < chars.len() && chars[pos].is_ascii_digit() {
                    prec = prec * 10 + chars[pos].to_digit(10).unwrap() as usize;
                    pos += 1;
                }
                precision = Some(prec);
            }
        }
        let conversion = if pos < chars.len() {
            let c = chars[pos];
            pos += 1;
            c
        } else {
            '\0'
        };
        let raw: String = chars[start..pos].iter().collect();
        pieces.push(Err(ConvSpec {
            zero_pad,
            plus,
            minus,
            space,
            alt,
            width,
            precision,
            conversion,
            arg_index,
            width_star,
            precision_star,
            width_arg_index,
            precision_arg_index,
            raw,
        }));
    }
    if !literal.is_empty() {
        pieces.push(Ok(literal));
    }
    pieces
}

/// Format one recycled element against one conversion spec.
pub fn format_spec(
    heap: &Heap,
    interner: &SymbolInterner,
    spec: &ConvSpec,
    input: ValueId,
    index: usize,
) -> String {
    let len = vector_length(heap, input).unwrap_or(1).max(1);
    let i = index % len;
    let int_value = |heap: &Heap| -> i64 {
        match heap.object(input) {
            Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                values.get(i).copied().unwrap_or(0) as i64
            }
            Some(RObject::Real(values)) => values.get(i).copied().unwrap_or(0.0) as i64,
            _ => 0,
        }
    };
    let real_value = |heap: &Heap| -> f64 {
        match heap.object(input) {
            Some(RObject::Real(values)) => values.get(i).copied().unwrap_or(0.0),
            Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                values.get(i).copied().unwrap_or(0) as f64
            }
            _ => 0.0,
        }
    };
    // GNU's NA lattice exactly as sprintf.c arranges — numeric missingness
    // rendering the two letters regardless of conversion exactly as the
    // string arrangement arranges, integer NA and the NA_real payload both
    // answering before any digit formatting.
    let is_na_value = |heap: &Heap| -> bool {
        match heap.object(input) {
            Some(RObject::Real(values)) => values
                .get(i)
                .map(|v| v.to_bits() == r_core::object::NA_REAL_BITS)
                .unwrap_or(false),
            Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => values
                .get(i)
                .map(|&v| v == r_core::object::NA_INTEGER)
                .unwrap_or(false),
            _ => false,
        }
    };
    // GNU's uniform numeric discipline: the sign (+/-/space) leads, zero
    // padding follows the sign, and width justification pads with spaces —
    // left when the minus flag is present.
    let finish = |digits: String, negative: bool, spec: &ConvSpec| -> String {
        let sign = if negative {
            "-"
        } else if spec.plus {
            "+"
        } else if spec.space {
            " "
        } else {
            ""
        };
        let core_len = sign.len() + digits.len();
        if spec.zero_pad && !spec.minus && spec.width > core_len {
            format!("{}{}{}", sign, "0".repeat(spec.width - core_len), digits)
        } else if spec.width > core_len {
            if spec.minus {
                format!("{}{}{}", sign, digits, " ".repeat(spec.width - core_len))
            } else {
                format!("{}{}{}", " ".repeat(spec.width - core_len), sign, digits)
            }
        } else {
            format!("{sign}{digits}")
        }
    };
    match spec.conversion {
        'd' | 'i' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = int_value(heap);
            finish(v.unsigned_abs().to_string(), v < 0, spec)
        }
        'x' | 'X' | 'o' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = int_value(heap);
            let bits = v as i32 as u32;
            let mut digits = match spec.conversion {
                'x' => format!("{:x}", bits),
                'X' => format!("{:X}", bits),
                _ => format!("{:o}", bits),
            };
            if spec.alt && bits != 0 {
                match spec.conversion {
                    'x' => digits.insert_str(0, "0x"),
                    'X' => digits.insert_str(0, "0X"),
                    _ => {
                        if !digits.starts_with('0') {
                            digits.insert(0, '0');
                        }
                    }
                }
            }
            finish(digits, false, spec)
        }
        'f' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = real_value(heap);
            // GNU's special values print as text regardless of the
            // conversion — %f of Inf answering "Inf" exactly.
            if v.is_nan() {
                finish("NaN".to_string(), false, spec)
            } else if v.is_infinite() {
                finish("Inf".to_string(), v.is_sign_negative(), spec)
            } else {
                let decimals = spec.precision.unwrap_or(6);
                let mut fixed = format!("{:.*}", decimals, v.abs());
                if spec.alt && !fixed.contains('.') {
                    fixed.push('.');
                }
                finish(fixed, v.is_sign_negative(), spec)
            }
        }
        'e' | 'E' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = real_value(heap);
            if v.is_nan() {
                return finish("NaN".to_string(), false, spec);
            }
            if v.is_infinite() {
                return finish("Inf".to_string(), v.is_sign_negative(), spec);
            }
            let decimals = spec.precision.unwrap_or(6);
            let raw = format!("{:.*e}", decimals, v.abs());
            // Rust prints 1.23e3 — GNU wants 1.23e+03: signed, two digits.
            let (mantissa, exp) = raw.split_once('e').unwrap_or((&raw, "0"));
            let mut mantissa_str = mantissa.to_string();
            if spec.alt && !mantissa_str.contains('.') {
                mantissa_str.push('.');
            }
            let exp_value: i32 = exp.parse().unwrap_or(0);
            let exp_text = format!(
                "{}{:02}",
                if exp_value < 0 { "-" } else { "+" },
                exp_value.abs()
            );
            let marker = if spec.conversion == 'E' { "E" } else { "e" };
            finish(
                format!("{mantissa_str}{marker}{exp_text}"),
                v.is_sign_negative(),
                spec,
            )
        }
        'g' | 'G' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = real_value(heap);
            if v.is_nan() {
                return finish("NaN".to_string(), false, spec);
            }
            if v.is_infinite() {
                return finish("Inf".to_string(), v.is_sign_negative(), spec);
            }
            let prec = spec.precision.unwrap_or(6).max(1);
            let abs = v.abs();
            let exp = if abs == 0.0 {
                0
            } else {
                abs.log10().floor() as i32
            };
            let text = if exp < -4 || exp >= prec as i32 {
                // scientific with prec-1 mantissa decimals; alternate form '#'
                // retains trailing zeros and always includes the decimal point.
                let raw = format!("{:.*e}", prec - 1, abs);
                let (mantissa, exponent) = raw.split_once('e').unwrap_or((&raw, "0"));
                let mantissa = if spec.alt {
                    if mantissa.contains('.') {
                        mantissa.to_string()
                    } else {
                        format!("{mantissa}.")
                    }
                } else {
                    mantissa
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_string()
                };
                let exp_value: i32 = exponent.parse().unwrap_or(0);
                let marker = if spec.conversion == 'G' { "E" } else { "e" };
                format!(
                    "{}{}{}{:02}",
                    mantissa,
                    marker,
                    if exp_value < 0 { "-" } else { "+" },
                    exp_value.abs()
                )
            } else {
                let decimals = (prec as i32 - 1 - exp).max(0) as usize;
                let mut fixed = format!("{:.*}", decimals, abs);
                // printf's %g suppression applies only to trailing zeros in
                // the fractional part (and is disabled under '#' alternate form).
                if spec.alt {
                    if !fixed.contains('.') {
                        fixed.push('.');
                    }
                    fixed
                } else if fixed.contains('.') {
                    fixed
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_string()
                } else {
                    fixed
                }
            };
            finish(text, v.is_sign_negative(), spec)
        }
        'a' | 'A' => {
            if is_na_value(heap) {
                return finish("NA".to_string(), false, spec);
            }
            let v = real_value(heap);
            if v.is_nan() {
                finish("NaN".to_string(), false, spec)
            } else if v.is_infinite() {
                finish("Inf".to_string(), v.is_sign_negative(), spec)
            } else if v == 0.0 {
                let digits = match spec.precision {
                    Some(0) | None => "0x0p+0".to_string(),
                    Some(p) => format!("0x0.{}p+0", "0".repeat(p)),
                };
                finish(digits, v.is_sign_negative(), spec)
            } else {
                let abs = v.abs();
                let bits = abs.to_bits();
                let raw_exp = ((bits >> 52) & 0x7ff) as i32;
                let fraction = bits & ((1u64 << 52) - 1);
                let (mut exponent, mut significand) = if raw_exp == 0 {
                    (-1022, fraction)
                } else {
                    (raw_exp - 1023, (1u64 << 52) | fraction)
                };
                // Normalize subnormals into the same 1.xxx * 2^exponent
                // lattice exactly as the binary significand arranges.
                while significand != 0 && (significand & (1u64 << 52)) == 0 {
                    significand <<= 1;
                    exponent -= 1;
                }
                let default_precision = spec.precision.is_none();
                let precision = spec.precision.unwrap_or(13);
                let scaled = if precision >= 13 {
                    let extra = precision - 13;
                    significand
                        .checked_shl((4 * extra) as u32)
                        .unwrap_or(significand)
                } else {
                    let shift = 52 - 4 * precision;
                    let mut base = significand >> shift;
                    let remainder = significand & ((1u64 << shift) - 1);
                    let half = 1u64 << (shift - 1);
                    if remainder > half || (remainder == half && (base & 1) == 1) {
                        base += 1;
                    }
                    // Rounding 1.ffff... upward carries into 2.0; C's %a
                    // renormalizes that to 1.0 with the exponent advanced.
                    if base >= (2u64 << (4 * precision)) {
                        base >>= 1;
                        exponent += 1;
                    }
                    base
                };
                let leading = if precision == 0 {
                    scaled
                } else {
                    scaled >> (4 * precision)
                };
                let frac_bits = if precision == 0 {
                    0
                } else {
                    scaled & ((1u64 << (4 * precision)) - 1)
                };
                let mut frac = String::new();
                if precision > 0 {
                    frac.push('.');
                    for digit in (0..precision).rev() {
                        let nibble = (frac_bits >> (4 * digit)) & 0xf;
                        frac.push(char::from_digit(nibble as u32, 16).unwrap());
                    }
                }
                if default_precision {
                    while frac.ends_with('0') {
                        frac.pop();
                    }
                    if frac.ends_with('.') {
                        frac.pop();
                    }
                }
                let text = format!(
                    "0x{:x}{}p{}{}",
                    leading,
                    frac,
                    if exponent < 0 { "-" } else { "+" },
                    exponent.abs()
                );
                finish(text, v.is_sign_negative(), spec)
            }
        }
        _ => {
            // %s — string coercion of the element, width-justified without
            // sign discipline. GNU's list lattice exactly — elements
            // coercing through their own type exactly as the arrangement
            // arranges, language objects deparsing exactly as print.c.
            let element_text = |heap: &Heap, interner: &SymbolInterner, elem: ValueId| -> String {
                match heap.object(elem) {
                    Some(RObject::Nil) | None => "NULL".to_string(),
                    Some(RObject::String(values)) => values
                        .first()
                        .map(|v| interner.utf8_text(*v).into_owned())
                        .unwrap_or_default(),
                    Some(RObject::Real(values)) => {
                        r_core::print::format_real(values.first().copied().unwrap_or(0.0))
                    }
                    Some(RObject::Integer(values)) => values
                        .first()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                "NA".to_string()
                            } else {
                                v.to_string()
                            }
                        })
                        .unwrap_or_default(),
                    Some(RObject::Logical(values)) => values
                        .first()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                "NA".to_string()
                            } else if *v != 0 {
                                "TRUE".to_string()
                            } else {
                                "FALSE".to_string()
                            }
                        })
                        .unwrap_or_default(),
                    Some(RObject::Raw(values)) => values
                        .first()
                        .map(|v| format!("{:02x}", v))
                        .unwrap_or_default(),
                    Some(RObject::Primitive(id)) => {
                        let name = primitive_names()
                            .iter()
                            .find(|n| primitive_id_for_name(n) == Some(*id))
                            .copied()
                            .unwrap_or("?");
                        format!(".Primitive(\"{}\")", name)
                    }
                    Some(_) => r_core::print::deparse(heap, interner, elem),
                }
            };
            let text = match heap.object(input) {
                Some(RObject::String(values)) => values
                    .get(i)
                    .map(|v| {
                        let text = interner.utf8_text(*v);
                        if text == "\0NA" {
                            "NA".to_string()
                        } else {
                            text.into_owned()
                        }
                    })
                    .unwrap_or_default(),
                Some(RObject::Real(values)) => {
                    r_core::print::format_real(values.get(i).copied().unwrap_or(0.0))
                }
                Some(RObject::Integer(values)) => values
                    .get(i)
                    .map(|v| {
                        if *v == r_core::object::NA_INTEGER {
                            "NA".to_string()
                        } else {
                            v.to_string()
                        }
                    })
                    .unwrap_or_default(),
                Some(RObject::Logical(values)) => values
                    .get(i)
                    .map(|v| {
                        if *v == r_core::object::NA_INTEGER {
                            "NA".to_string()
                        } else if *v != 0 {
                            "TRUE".to_string()
                        } else {
                            "FALSE".to_string()
                        }
                    })
                    .unwrap_or_default(),
                Some(RObject::Raw(values)) => values
                    .get(i)
                    .map(|v| format!("{:02x}", v))
                    .unwrap_or_default(),
                Some(RObject::List(items)) | Some(RObject::Expression(items)) => items
                    .get(i)
                    .map(|elem| element_text(heap, interner, *elem))
                    .unwrap_or_default(),
                Some(RObject::Primitive(id)) => {
                    // GNU's primitive form exactly — the dotted print
                    // arrangement naming exactly as the arrangement arranges.
                    let name = primitive_names()
                        .iter()
                        .find(|n| primitive_id_for_name(n) == Some(*id))
                        .copied()
                        .unwrap_or("?");
                    format!(".Primitive(\"{}\")", name)
                }
                Some(RObject::Language { .. })
                | Some(RObject::Symbol { .. })
                | Some(RObject::Closure { .. }) => r_core::print::deparse(heap, interner, input),
                _ => String::new(),
            };
            let text = if let Some(precision) = spec.precision {
                text.chars().take(precision).collect::<String>()
            } else {
                text
            };
            if spec.width > text.len() {
                let padding = spec.width - text.len();
                if spec.minus {
                    format!("{}{}", text, " ".repeat(padding))
                } else if spec.zero_pad {
                    format!("{}{}", "0".repeat(padding), text)
                } else {
                    format!("{}{}", " ".repeat(padding), text)
                }
            } else {
                text
            }
        }
    }
}

/// format() returns a character payload but keeps the input's vector
/// geometry exactly as GNU's format.default: names for vectors and dim +
/// dimnames for matrices/arrays ride the formatted result, while class is
/// deliberately not carried across.
fn format_preserve_geometry(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    formatted: ValueId,
) -> Result<ValueId, RSignal> {
    let mut out = formatted;
    for attr_name in ["names", "dim", "dimnames"] {
        if let Some(attr_value) = get_attrib(heap, interner, source, attr_name) {
            out = copy_with_attrib(heap, interner, out, attr_name, attr_value)?;
        }
    }
    Ok(out)
}

/// GNU's formatReal scientific-determination lattice exactly as format.c —
/// per element computing the decimal exponent and significant-digit count
/// under the print-digits cap exactly as the alpha arrangement arranges.
/// Returns (negative, kpower, nsig, roundingwidens).
fn format_scientific_params(x: f64, digits: usize) -> (bool, i32, usize, bool) {
    // GNU format.c's scientific() exactly on the double-precision aarch64
    // lattice: exact power-table scaling where possible, the denormal-safe
    // (r * 1e303) / 10^(kp+303) rearrangement below the normal range,
    // nearbyint's ties-to-even alpha rounding, and the sprintf lattice once
    // the requested precision exceeds the double mantissa. The earlier
    // naive r/10^kp division underflowed for subnormals and produced the
    // "infe-311" mantissa corruption.
    const TBL: [f64; 23] = [
        1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09, 1e10, 1e11, 1e12, 1e13, 1e14,
        1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
    ];
    const KP_MAX: i32 = 22;
    if x == 0.0 {
        return (false, 0, 1, false);
    }
    let neg = x < 0.0;
    let r = x.abs();
    let dig = digits as i32;
    if dig >= 16 {
        // format_via_sprintf: read the exponent and last nonzero digit off
        // the correctly-rounded %#.*e rendering exactly as GNU does once
        // digits exceeds DBL_DIG.
        let rendered = format!("{:.*e}", (dig - 1) as usize, r);
        let epos = rendered.find('e').unwrap_or(rendered.len());
        let kpower: i32 = rendered[epos + 1..].parse().unwrap_or(0);
        let bytes = rendered.as_bytes();
        let mut nsig = 1usize;
        for i in (2..=dig as usize).rev() {
            if i < bytes.len() && bytes[i] != b'0' {
                nsig = i;
                break;
            }
        }
        return (neg, kpower, nsig, false);
    }
    let mut kp = r.log10().floor() as i32 - dig + 1;
    let mut r_prec = r;
    if kp.abs() <= KP_MAX {
        if kp >= 0 {
            r_prec /= TBL[kp as usize];
        } else {
            r_prec *= TBL[(-kp) as usize];
        }
    } else if kp <= -308 {
        r_prec = (r_prec * 1e303) / 10f64.powi(kp + 303);
    } else {
        r_prec /= 10f64.powi(kp);
    }
    if r_prec < TBL[(dig - 1) as usize] {
        r_prec *= 10.0;
        kp -= 1;
    }
    let mut alpha = r_prec.round_ties_even();
    let mut nsig = digits;
    for _ in 1..=digits {
        alpha /= 10.0;
        if alpha == alpha.floor() {
            nsig -= 1;
        } else {
            break;
        }
    }
    let mut kp2 = kp;
    if nsig == 0 && digits > 0 {
        nsig = 1;
        kp2 += 1;
    }
    let kpower = kp2 + dig - 1;
    // roundingwidens exactly as the fuzz arrangement.
    let mut rgt = dig - kpower;
    rgt = rgt.clamp(0, KP_MAX);
    let fuzz = 0.5 / TBL[rgt as usize];
    let roundingwidens = kpower > 0 && kpower <= KP_MAX && r < TBL[kpower as usize] - fuzz;
    (neg, kpower, nsig, roundingwidens)
}

/// GNU's formatReal vector arrangement exactly as format.c — deciding the
/// fixed-versus-scientific lattice by width comparison, fixed winning ties
/// exactly as the scipen arrangement arranges. Returns (width, decimals,
/// scientific_exp_digits) with scientific_exp_digits zero for fixed.
/// Return arrangement: (width, decimals, exp_digits, fixed_width,
/// fixed_decimals) — the scientific triple riding exp_digits nonzero and
/// the fixed pair feeding forced arrangements exactly as format.c arranges.
pub(super) fn format_real_vector_params(
    xs: &[f64],
    digits: usize,
    nsmall: usize,
    scipen: i32,
) -> (usize, usize, i32, usize, usize) {
    let na_bits = r_core::object::NA_REAL_BITS;
    let mut neg = false;
    let mut mnl = i32::MAX;
    let mut mxl = i32::MIN;
    let mut rgt = i32::MIN;
    let mut mxsl = i32::MIN;
    let mut mxns = i32::MIN;
    for &x in xs {
        if x.is_nan() || x.to_bits() == na_bits || x.is_infinite() {
            continue;
        }
        let (neg_i, kpower, nsig, rw) = format_scientific_params(x, digits);
        let mut left = kpower + 1;
        if rw {
            left -= 1;
        }
        let sleft = (neg_i as i32) + if left <= 0 { 1 } else { left };
        let right = nsig as i32 - left;
        if neg_i {
            neg = true;
        }
        if right > rgt {
            rgt = right;
        }
        if left > mxl {
            mxl = left;
        }
        if left < mnl {
            mnl = left;
        }
        if sleft > mxsl {
            mxsl = sleft;
        }
        if nsig as i32 > mxns {
            mxns = nsig as i32;
        }
    }
    if digits == 0 {
        rgt = 0;
    }
    if mxl < 0 {
        mxsl = 1 + neg as i32;
    }
    if rgt < 0 {
        rgt = 0;
    }
    let w_f = mxsl + rgt + if rgt != 0 { 1 } else { 0 };
    let e = if mxl > 100 || mnl <= -99 { 2 } else { 1 };
    if mxns == i32::MIN {
        return (0, 0, 0, 0, 0);
    }
    let mut d = mxns - 1;
    let neg_i = neg as i32;
    let w_e = neg_i + if d > 0 { 1 } else { 0 } + d + 4 + e;
    // Both arrangements answering exactly as the format.c lattice — the
    // fixed pair riding the nsmall adjustment exactly as GNU arranges.
    let mut fixed_rgt = rgt;
    let mut fixed_wf = w_f;
    if nsmall as i32 > fixed_rgt {
        fixed_rgt = nsmall as i32;
        fixed_wf = mxsl + fixed_rgt + if fixed_rgt != 0 { 1 } else { 0 };
    }
    if w_f <= w_e + scipen {
        (
            fixed_wf as usize,
            fixed_rgt as usize,
            0,
            fixed_wf as usize,
            fixed_rgt as usize,
        )
    } else {
        let w = neg_i + if d > 0 { 1 } else { 0 } + d + 4 + e;
        if d < 0 {
            d = 0;
        }
        (
            w as usize,
            d as usize,
            e,
            fixed_wf as usize,
            fixed_rgt as usize,
        )
    }
}

/// formatC(x, digits, width, format, flag) — GNU's numeric formatting
/// core: f fixed, e scientific, g significant — width padding and flag
/// zero/sign handling exactly as the common cases demand.
pub fn formatc_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "digits",
            "width",
            "format",
            "flag",
            "mode",
            "big.mark",
            "big.interval",
            "small.mark",
            "small.interval",
            "decimal.mark",
            "preserve.width",
            "zero.print",
            "drop0trailing",
        ],
    )?;
    let input = positional
        .first()
        .copied()
        .flatten()
        .unwrap_or(ValueId::NIL);
    // GNU's mode lattice exactly as formatC's R-level arrangement: the
    // storage mode decides the integer versus double branch before any
    // format coercion — explicit f/e/E/g/G/fg lifts integers to double,
    // explicit "d" lowers double to integer.
    let input_is_integer = matches!(heap.object(input), Some(RObject::Integer(_)));
    let format_given = positional.get(3).copied().flatten().map(|v| {
        string_vec(heap, interner, v)
            .first()
            .cloned()
            .unwrap_or_else(|| "g".to_string())
    });
    let integer_mode = match format_given.as_deref() {
        Some("f") | Some("e") | Some("E") | Some("g") | Some("G") | Some("fg") => false,
        Some("d") => true,
        _ => input_is_integer,
    };
    let format = format_given.unwrap_or_else(|| {
        if integer_mode {
            "d".to_string()
        } else {
            "g".to_string()
        }
    });
    let reals = reals_of_value(heap, input).map_err(RSignal::from)?;
    // GNU's digits lattice exactly: NULL digits resolves to two for the
    // integer mode and four for double; a negative explicit digits is
    // GNU's six exactly as the R-level arrangement assigns.
    let digits_value = positional
        .get(1)
        .copied()
        .flatten()
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied());
    let digits = match digits_value {
        None => {
            if integer_mode {
                2
            } else {
                4
            }
        }
        Some(d) if d < 0.0 => 6,
        Some(d) => d as usize,
    };
    // GNU's width default exactly as formatC documents: width NULL with
    // digits equally NULL is one; otherwise width unspecified is
    // digits+1; an explicit zero means digits; negative widths
    // left-justify through the '-' flag over their magnitude.
    let width_value = positional
        .get(2)
        .copied()
        .flatten()
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied());
    let mut left_width = false;
    let width = match width_value {
        None if digits_value.is_none() => 1,
        None => digits + 1,
        Some(0.0) => digits,
        Some(w) => {
            left_width = w < 0.0;
            w.abs() as usize
        }
    };
    let mut flag = positional
        .get(4)
        .copied()
        .flatten()
        .map(|v| {
            string_vec(heap, interner, v)
                .first()
                .cloned()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    if left_width && !flag.contains('-') {
        flag.push('-');
    }
    let out: Vec<r_core::intern::InternedStr> = reals
        .iter()
        .map(|&v| {
            let body = if v.is_nan() {
                "NA".to_string()
            } else if v.is_infinite() {
                if v > 0.0 {
                    "Inf".to_string()
                } else {
                    "-Inf".to_string()
                }
            } else {
                match format.as_str() {
                    "e" => {
                        let rendered = format!("{:.*e}", digits, v);
                        // GNU renders exponents signed with two digits.
                        match rendered.split_once('e') {
                            Some((mantissa, exponent)) => {
                                let exp_value: i32 = exponent.parse().unwrap_or(0);
                                format!(
                                    "{}e{}{:02}",
                                    mantissa,
                                    if exp_value < 0 { "-" } else { "+" },
                                    exp_value.abs()
                                )
                            }
                            None => rendered,
                        }
                    }
                    "fg" => {
                        // GNU's hybrid fixed/significant lattice: digits is the
                        // minimum significant-digit count. Numbers smaller than
                        // one gain enough fractional places to reach it, while
                        // numbers at one or above never discard integer digits —
                        // the fractional precision clamps at zero rather than
                        // rounding away whole decades. The alternate flag keeps
                        // trailing zeroes and the decimal point; otherwise both
                        // trim exactly as fg arranges. Zero itself stays "0".
                        if v == 0.0 {
                            if v.is_sign_negative() {
                                "-0".to_string()
                            } else {
                                "0".to_string()
                            }
                        } else {
                            let exponent = v.abs().log10().floor() as i32;
                            let decimals = (digits as i32 - exponent - 1).max(0) as usize;
                            let rendered = format!("{:.*}", decimals, v);
                            if flag.contains('#') {
                                if !rendered.contains('.') {
                                    format!("{}.", rendered)
                                } else {
                                    rendered
                                }
                            } else if rendered.contains('.') {
                                rendered
                                    .trim_end_matches('0')
                                    .trim_end_matches('.')
                                    .to_string()
                            } else {
                                rendered
                            }
                        }
                    }
                    "g" => {
                        // Significant digits exactly as printf %g — the zero
                        // branch preserving the sign bit exactly as IEEE
                        // signed zero requires.
                        if v == 0.0 {
                            // R's formatC %g lattice drops trailing zeroes even
                            // at exact zero unless the alternate-form flag is
                            // explicitly present — unlike libc printf %g.
                            let body = if flag.contains('#') {
                                format!("{:.*}", digits.saturating_sub(1), 0.0f64)
                            } else {
                                "0".to_string()
                            };
                            if v.is_sign_negative() {
                                format!("-{}", body)
                            } else {
                                body
                            }
                        } else {
                            let exponent = v.abs().log10().floor() as i32;
                            if exponent < -4 || exponent >= digits as i32 {
                                let rendered = format!("{:.*e}", digits.saturating_sub(1), v);
                                match rendered.split_once('e') {
                                    Some((mantissa, exponent)) => {
                                        let trimmed = if flag.contains('#') {
                                            mantissa
                                        } else {
                                            mantissa.trim_end_matches('0').trim_end_matches('.')
                                        };
                                        let exp_value: i32 = exponent.parse().unwrap_or(0);
                                        format!(
                                            "{}e{}{:02}",
                                            trimmed,
                                            if exp_value < 0 { "-" } else { "+" },
                                            exp_value.abs()
                                        )
                                    }
                                    None => rendered,
                                }
                            } else {
                                let decimals = (digits as i32 - exponent - 1).max(0) as usize;
                                let rendered = format!("{:.*}", decimals, v);
                                if rendered.contains('.') && !flag.contains('#') {
                                    rendered
                                        .trim_end_matches('0')
                                        .trim_end_matches('.')
                                        .to_string()
                                } else {
                                    rendered
                                }
                            }
                        }
                    }
                    // GNU's integer lattice exactly — format "d" renders the
                    // integral arrangement with no inherent padding: digits
                    // only feeds the width defaulting lattice, never minimum
                    // integer width, exactly as formatC's oracle output
                    // arranges.
                    "d" => format!("{}", v as i64),
                    _ => format!("{:.*}", digits, v),
                }
            };
            // Sign flags exactly as printf: + forces, space reserves.
            let signed = if v.is_nan() || v.is_infinite() {
                body
            } else if flag.contains('+') && !body.starts_with('-') {
                format!("+{}", body)
            } else if flag.contains(' ') && !body.starts_with('-') {
                format!(" {}", body)
            } else {
                body
            };
            // Width padding: zero-padding after any sign exactly as printf.
            let padded = if signed.len() < width && !(format == "fg" && v == 0.0) {
                let gap = width - signed.len();
                if flag.contains('0') && !v.is_nan() {
                    if let Some(stripped) = signed.strip_prefix('-') {
                        format!("-{}{}", "0".repeat(gap), stripped)
                    } else if let Some(stripped) = signed.strip_prefix('+') {
                        format!("+{}{}", "0".repeat(gap), stripped)
                    } else {
                        format!("{}{}", "0".repeat(gap), signed)
                    }
                } else if flag.contains('-') {
                    format!("{}{}", signed, " ".repeat(gap))
                } else {
                    format!("{}{}", " ".repeat(gap), signed)
                }
            } else {
                signed
            };
            interner.intern_string(&padded)
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn format_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_formatinfo exactly — format.info(x, digits,
    // nsmall) positional: digits NULL keeps R_print.digits at
    // the seven-default, anything outside 1..=22 is GNU's
    // invalid-digits error, nsmall outside 0..=20 the invalid
    // nsmall one. Real input answers the width/digits/exponent
    // triple exactly as formatReal's fixed-versus-scientific
    // arrangement; complex its re/im pair; other atomic vectors
    // the single maximum width; anything else GNU's atomic-only
    // error.
    fn scientific(x: f64, digits: i32) -> (i32, i32, i32, bool) {
        // GNU's scientific() exactly — neg, kpower, nsig and the
        // roundingwidens flag, the double-precision branch
        // matching GNU's aarch64 build where long double
        // carries no extra precision.
        const TBL: [f64; 23] = [
            1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09, 1e10, 1e11, 1e12, 1e13,
            1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
        ];
        const KP_MAX: i32 = 22;
        if x == 0.0 {
            return (0, 0, 1, false);
        }
        let neg = if x < 0.0 { 1 } else { 0 };
        let r = x.abs();
        if digits >= 16 {
            // format_via_sprintf for beyond-double precision:
            // parse the %#.*e rendering exactly as GNU.
            let d = digits as usize;
            let rendered = format!("{:.*e}", d - 1, r);
            let epos = rendered.find('e').unwrap_or(rendered.len());
            let kpower: i32 = rendered[epos + 1..].parse().unwrap_or(0);
            let mantissa = &rendered[..epos];
            let mut nsig = d as i32;
            let digits_part: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
            for i in (2..=d as i32).rev() {
                let idx = i as usize - 1;
                if idx < digits_part.len() && digits_part.as_bytes()[idx] != b'0' {
                    nsig = i;
                    break;
                }
                if i == 2 {
                    nsig = 1;
                }
            }
            return (neg, kpower, nsig, false);
        }
        let mut kp = r.log10().floor() as i32 - digits + 1;
        let mut r_prec = r;
        if kp.abs() <= KP_MAX {
            if kp >= 0 {
                r_prec /= TBL[kp as usize];
            } else {
                r_prec *= TBL[(-kp) as usize];
            }
        } else if kp <= -308 {
            r_prec = (r_prec * 1e303) / 10f64.powi((kp + 303).min(308));
        } else {
            r_prec /= 10f64.powi(kp);
        }
        if digits >= 1 && (digits as usize) <= TBL.len() && r_prec < TBL[(digits - 1) as usize] {
            r_prec *= 10.0;
            kp -= 1;
        }
        let mut alpha = r_prec.round_ties_even();
        let mut nsig = digits;
        for _ in 1..=digits {
            alpha /= 10.0;
            if alpha == alpha.floor() {
                nsig -= 1;
            } else {
                break;
            }
        }
        if nsig == 0 && digits > 0 {
            nsig = 1;
            kp += 1;
        }
        let kpower = kp + digits - 1;
        let mut rgt = digits - kpower;
        rgt = rgt.clamp(0, KP_MAX);
        let fuzz = 0.5 / TBL[rgt as usize];
        let roundingwidens = kpower > 0 && kpower <= KP_MAX && r < TBL[kpower as usize] - fuzz;
        (neg, kpower, nsig, roundingwidens)
    }
    fn format_real_widths(
        vals: &[f64],
        nsmall: i32,
        digits_opt: i32,
        na_width: i32,
        scipen: i32,
    ) -> (i32, i32, i32) {
        // GNU's formatReal exactly — the fixed-versus-scientific
        // trade with the exact mxsl/rgt/mxns accumulation.
        let na_bits = r_core::object::NA_REAL_BITS;
        let mut naflag = false;
        let mut nanflag = false;
        let mut posinf = false;
        let mut neginf = false;
        let mut neg = 0i32;
        let mut mnl = i32::MAX;
        let mut mxl = i32::MIN;
        let mut rgt = i32::MIN;
        let mut mxsl = i32::MIN;
        let mut mxns = i32::MIN;
        for &v in vals {
            let finite = v.is_finite();
            if !finite {
                if v.to_bits() == na_bits {
                    naflag = true;
                } else if v.is_nan() {
                    nanflag = true;
                } else if v > 0.0 {
                    posinf = true;
                } else {
                    neginf = true;
                }
            } else {
                let (neg_i, kpower, nsig, roundingwidens) = scientific(v, digits_opt);
                let mut left = kpower + 1;
                if roundingwidens {
                    left -= 1;
                }
                let sleft = neg_i + if left <= 0 { 1 } else { left };
                let right = nsig - left;
                if neg_i != 0 {
                    neg = 1;
                }
                if right > rgt {
                    rgt = right;
                }
                if left > mxl {
                    mxl = left;
                }
                if left < mnl {
                    mnl = left;
                }
                if sleft > mxsl {
                    mxsl = sleft;
                }
                if nsig > mxns {
                    mxns = nsig;
                }
            }
        }
        if digits_opt == 0 {
            rgt = 0;
        }
        if mxl < 0 {
            mxsl = 1 + neg;
        }
        if rgt < 0 {
            rgt = 0;
        }
        let mut w_f = mxsl + rgt + i32::from(rgt != 0);
        let mut e = if mxl > 100 || mnl <= -99 { 2 } else { 1 };
        let mut d;
        let mut w;
        if mxns != i32::MIN {
            d = mxns - 1;
            w = neg + i32::from(d > 0) + d + 4 + e;
            if w_f <= w + scipen {
                e = 0;
                if nsmall > rgt {
                    rgt = nsmall;
                    w_f = mxsl + rgt + i32::from(rgt != 0);
                }
                d = rgt;
                w = w_f;
            }
        } else {
            w = 0;
            d = 0;
            e = 0;
        }
        if naflag && w < na_width {
            w = na_width;
        }
        if nanflag && w < 3 {
            w = 3;
        }
        if posinf && w < 3 {
            w = 3;
        }
        if neginf && w < 4 {
            w = 4;
        }
        (w, d, e)
    }
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let x = operands[0];
    let mut digits = lookup_option(heap, interner, "digits")
        .and_then(|value| numeric_vector(heap, value).first().copied())
        .filter(|d| d.is_finite())
        .map(|d| d as i32)
        .unwrap_or(7)
        .clamp(1, 22);
    if operands[1] != ValueId::NIL {
        let dv = numeric_vector(heap, operands[1])
            .first()
            .copied()
            .unwrap_or(f64::NAN);
        if dv.is_nan() || dv < 1.0 || dv > 22.0 {
            return Err(EvalError::Condition("invalid 'digits' argument".to_string()).into());
        }
        digits = dv as i32;
    }
    let nsv = numeric_vector(heap, operands[2])
        .first()
        .copied()
        .unwrap_or(f64::NAN);
    if nsv.is_nan() || nsv < 0.0 || nsv > 20.0 {
        return Err(EvalError::Condition("invalid 'nsmall' argument".to_string()).into());
    }
    let nsmall = nsv as i32;
    let na_width = 2i32;
    let scipen = lookup_option(heap, interner, "scipen")
        .and_then(|value| numeric_vector(heap, value).first().copied())
        .filter(|d| d.is_finite())
        .map(|d| d as i32)
        .unwrap_or(0);
    let nchar_len = |s: &str| s.chars().count() as i32;
    let widths: Vec<i32> = match heap.object(x) {
        Some(RObject::Logical(vals)) => {
            let mut w = 1i32;
            for &v in vals {
                if v == r_core::object::NA_INTEGER {
                    if w < na_width {
                        w = na_width;
                    }
                } else if v != 0 && w < 4 {
                    w = 4;
                } else if v == 0 && w < 5 {
                    w = 5;
                    break;
                }
            }
            vec![w]
        }
        Some(RObject::Integer(vals)) => {
            let mut w = 1i32;
            for &v in vals {
                if v == r_core::object::NA_INTEGER {
                    if w < na_width {
                        w = na_width;
                    }
                } else {
                    w = w.max(v.to_string().len() as i32);
                }
            }
            vec![w]
        }
        Some(RObject::Real(vals)) => {
            let (w, d, e) = format_real_widths(vals, nsmall, digits, na_width, scipen);
            vec![w, d, e]
        }
        Some(RObject::Complex(vals)) => {
            // GNU's formatComplex arrangement — the real parts
            // formatting exactly as formatReal, the imaginary
            // parts magnitude-wise with the sign position extra.
            let na_bits = r_core::object::NA_REAL_BITS;
            let re: Vec<f64> = vals.iter().map(|c| c.r).collect();
            let im_abs: Vec<f64> = vals
                .iter()
                .map(|c| {
                    if c.i.to_bits() == na_bits {
                        f64::from_bits(na_bits)
                    } else if c.i.is_nan() {
                        f64::NAN
                    } else {
                        c.i.abs()
                    }
                })
                .collect();
            let (w, d, e) = format_real_widths(&re, nsmall, digits, na_width, scipen);
            let (wi, di, ei) = format_real_widths(&im_abs, nsmall, digits, na_width, scipen);
            vec![w, d, e, wi, di, ei]
        }
        Some(RObject::String(vals)) => {
            let mut w = 0i32;
            for s in vals {
                let text = interner.string_text(*s);
                if text != "\0NA" && text != "__NA__" {
                    w = w.max(nchar_len(text));
                }
            }
            vec![w]
        }
        Some(RObject::Raw(_)) => vec![2],
        _ => {
            return Err(EvalError::Condition("atomic vector arguments only".to_string()).into());
        }
    };
    Ok(heap.alloc(RObject::Integer(widths)))
}

/// GNU's .deparseOpts lattice exactly as New-Internal.R arranges — the
/// control strings pmatch against the thirteen names in order, "all" and
/// "exact" expanding to their bit families with the mutual-exclusion
/// errors preserved, the final bitmap summing 2^(position - 2). The
/// .Internal integer form passes through directly.
pub(crate) fn deparse_control_bits(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
) -> Result<u32, RSignal> {
    match heap.object(control) {
        Some(RObject::Integer(vals))
            if vals.len() == 1 && vals[0] != r_core::object::NA_INTEGER =>
        {
            return Ok(vals[0] as u32);
        }
        Some(RObject::Real(vals)) if vals.len() == 1 && vals[0].is_finite() => {
            return Ok(vals[0] as u32);
        }
        Some(RObject::Nil) | None => return Ok(0),
        _ => {}
    }
    let words: Vec<String> = match heap.object(control) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => return Ok(r_core::print::DEFAULT_DEPARSE_OPTS),
    };
    if words.is_empty() {
        return Ok(0);
    }
    // The exact order GNU pins — the integer codes in Defn.h are
    // positions in this table.
    const NAMES: &[&str] = &[
        "all",
        "keepInteger",
        "quoteExpressions",
        "showAttributes",
        "useSource",
        "warnIncomplete",
        "delayPromises",
        "keepNA",
        "S_compatible",
        "hexNumeric",
        "digits17",
        "niceNames",
        "exact",
    ];
    // GNU's pmatch exactly — exact matches win outright, then unique
    // prefix matches; anything ambiguous or absent is NA.
    let mut positions: Vec<Option<usize>> = Vec::with_capacity(words.len());
    for word in &words {
        if let Some(exact) = NAMES.iter().position(|n| n == word) {
            positions.push(Some(exact + 1));
            continue;
        }
        let matches: Vec<usize> = NAMES
            .iter()
            .enumerate()
            .filter(|(_, n)| n.starts_with(word.as_str()) && !word.is_empty())
            .map(|(i, _)| i + 1)
            .collect();
        positions.push(if matches.len() == 1 {
            Some(matches[0])
        } else {
            None
        });
    }
    if positions.iter().any(|p| p.is_none()) {
        let bad: Vec<String> = words
            .iter()
            .zip(positions.iter())
            .filter(|(_, p)| p.is_none())
            .map(|(w, _)| format!("‘{w}’"))
            .collect();
        let joined = bad.join(", ");
        let message = if bad.len() == 1 {
            format!("deparse option {joined} is not recognized")
        } else {
            format!("deparse options {joined} are not recognized")
        };
        return Err(EvalError::Condition(message).into());
    }
    let mut opts: Vec<usize> = positions.into_iter().map(|p| p.unwrap()).collect();
    if opts.contains(&1) {
        if opts.contains(&13) {
            return Err(EvalError::Condition(
                "\"all\" and \"exact\" are mutually exclusive".to_string(),
            )
            .into());
        }
        let mut expanded: Vec<usize> = opts.iter().copied().filter(|&p| p != 1).collect();
        for p in [2usize, 3, 4, 5, 6, 8] {
            if !expanded.contains(&p) {
                expanded.push(p);
            }
        }
        if !opts.contains(&10) && !expanded.contains(&11) {
            expanded.push(11);
        }
        if !expanded.contains(&12) {
            expanded.push(12);
        }
        opts = expanded;
    } else if opts.contains(&13) {
        let mut expanded: Vec<usize> = opts.iter().copied().filter(|&p| p != 13).collect();
        for p in [2usize, 3, 4, 5, 6, 8, 10, 12] {
            if !expanded.contains(&p) {
                expanded.push(p);
            }
        }
        opts = expanded;
    }
    if opts.contains(&10) && opts.contains(&11) {
        return Err(EvalError::Condition(
            "\"hexNumeric\" and \"digits17\" are mutually exclusive".to_string(),
        )
        .into());
    }
    Ok(opts.iter().map(|p| 1u32 << (p - 2)).sum())
}

pub(super) fn deparse1_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's error lattice exactly — argument evaluation errors
    // propagating unchanged exactly as the primitive arrangement
    // arranges, never swallowed into the arity cascade. The public
    // signature is (expr, width.cutoff, backtick, control); tags are
    // retained here because control= is the common call shape.
    let mut operands: Vec<ValueId> = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while operands.len() < 5 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        operands.push(force_if_promise(heap, interner, evaluated)?);
        tags.push(match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        });
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if operands.is_empty() {
        return Err(EvalError::TypeError("deparse requires an object").into());
    }
    let tagged = |name: &str| tags.iter().position(|tag| tag.as_deref() == Some(name));
    let positional = |index: usize| {
        (index < operands.len() && tags.get(index).and_then(|t| t.as_deref()).is_none())
            .then_some(index)
    };
    let backtick_value = tagged("backtick")
        .or_else(|| positional(2))
        .map(|index| operands[index]);
    let control_value = tagged("control")
        .or_else(|| positional(3))
        .map(|index| operands[index]);
    // GNU's default is mode-dependent: bare symbols do not backtick,
    // while calls/expressions/functions do. The r-core renderer is
    // already quote-preserving for compound positions, so only the
    // bare-symbol surface needs the explicit mode bit.
    let default_backtick = !matches!(heap.object(operands[0]), Some(RObject::Symbol { .. }));
    let backtick = backtick_value
        .and_then(|value| match heap.object(value) {
            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => vals.first().copied(),
            _ => None,
        })
        .map(|v| v != 0 && v != r_core::object::NA_INTEGER)
        .unwrap_or(default_backtick);
    let cutoff = tagged("width.cutoff")
        .or_else(|| positional(1))
        .and_then(|i| usize::try_from(coercion::first_as_integer(heap, operands[i])).ok())
        .filter(|n| (20..=500).contains(n))
        .unwrap_or(60);
    // GNU's control lattice exactly as .deparseOpts arranges — the
    // .Internal form carries the integer bitmap directly, the public
    // string form translating through the same lattice here so direct
    // primitive calls keep their behavior. Missing control answers the
    // public default; explicit NULL or character(0) answers zero bits.
    let opts = match control_value {
        None => r_core::print::DEFAULT_DEPARSE_OPTS,
        Some(control) => deparse_control_bits(heap, interner, control)?,
    };
    let nlines = positional(4)
        .map(|index| coercion::first_as_integer(heap, operands[index]))
        .unwrap_or(-1);
    let text = r_core::print::try_deparse_with_width_control(
        heap,
        interner,
        operands[0],
        backtick,
        cutoff,
        opts,
    )?;
    // GNU's control lattice exactly — the quoteExpressions bit wraps
    // non-atomic language objects in quote() exactly as deparse.c's
    // control arrangement arranges; "all" carries every bit.
    let quote_expressions = opts & r_core::print::QUOTEEXPRESSIONS != 0;
    let quote_wrap = quote_expressions
        && matches!(
            heap.object(operands[0]),
            Some(RObject::Language { .. })
                | Some(RObject::Pairlist { .. })
                | Some(RObject::Symbol { .. })
        );
    // GNU's brace lattice exactly — braced blocks deparse across
    // lines: the opening brace alone, each statement indented four
    // spaces, the closing brace alone; quoteExpressions wraps the
    // first and last lines exactly as deparse.c arranges.
    let is_brace = match heap.object(operands[0]) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
            _ => false,
        },
        _ => false,
    };
    if is_brace {
        let mut lines: Vec<String> = vec!["{".to_string()];
        if let Some(RObject::Language { cdr, .. }) = heap.object(operands[0]) {
            let mut cursor = *cdr;
            for _ in 0..10_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                let step = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
                    _ => None,
                };
                match step {
                    Some((car, cdr)) => {
                        format_block_stmt(heap, interner, car, 1, "", &mut lines);
                        cursor = cdr;
                    }
                    _ => break,
                }
            }
        }
        lines.push("}".to_string());
        if quote_wrap {
            if let Some(first) = lines.first_mut() {
                *first = format!("quote({first}");
            }
            if let Some(last) = lines.last_mut() {
                *last = format!("{last})");
            }
        }
        // GNU's nlines truncation exactly as deparse1WithCutoff arranges.
        if nlines > 0 {
            lines.truncate(nlines as usize);
        }
        let interned: Vec<_> = lines.iter().map(|l| interner.intern_string(l)).collect();
        return Ok(heap.alloc(RObject::String(interned)));
    }
    let text = if quote_wrap {
        format!("quote({text})")
    } else {
        text
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    if nlines > 0 {
        lines.truncate(nlines as usize);
    }
    Ok(heap.alloc(RObject::String(
        lines
            .iter()
            .map(|line| interner.intern_string(line))
            .collect(),
    )))
}

/// GNU format.default argument matching exactly: exact tags win first,
/// then a unique prefix of the public formals partial-matches. The
/// simplified internal wrapper carries every non-x argument through dots,
/// so the primitive canonicalizes the tags before reading them.
fn format_control_tag(tag: &str) -> Option<&'static str> {
    const NAMES: &[&str] = &[
        "trim",
        "digits",
        "nsmall",
        "justify",
        "width",
        "na.encode",
        "scientific",
        "big.mark",
        "big.interval",
        "small.mark",
        "small.interval",
        "decimal.mark",
        "zero.print",
        "drop0trailing",
    ];
    if let Some(&exact) = NAMES.iter().find(|&&name| name == tag) {
        return Some(exact);
    }
    let mut matches = NAMES
        .iter()
        .filter(|&&name| !tag.is_empty() && name.starts_with(tag));
    let first = matches.next().copied();
    if matches.next().is_none() {
        first
    } else {
        None
    }
}

pub(super) fn format_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU's symbolic discipline exactly as format.R: language
    // objects deparse inline while expression vectors render the
    // whole expression() construction as one string.
    match heap.object(operands[0]) {
        Some(RObject::Expression(_)) => {
            let text = r_core::print::deparse(heap, interner, operands[0]);
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
        }
        Some(RObject::Language { .. }) => {
            let text = r_core::print::deparse(heap, interner, operands[0]);
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
        }
        Some(RObject::Symbol { name, .. }) => {
            let text = interner.symbol_name(*name).to_string();
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
        }
        Some(RObject::Environment { .. }) => {
            let text = r_core::print::encode_environment(heap, interner, operands[0]);
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
        }
        None if operands[0] == ValueId::EMPTY_ENV => {
            let text = r_core::print::encode_environment(heap, interner, operands[0]);
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
        }
        _ => {}
    }
    if is_posixct_classed(heap, interner, operands[0]) {
        let secs = numeric_vector(heap, operands[0]);
        let out: Vec<r_core::intern::InternedStr> = secs
            .iter()
            .map(|&s| {
                if s.is_nan() {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::civil::format_iso_datetime(s as i64))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    if is_date_classed(heap, interner, operands[0]) {
        let days = numeric_vector(heap, operands[0]);
        let out: Vec<r_core::intern::InternedStr> = days
            .iter()
            .map(|&d| {
                if d.is_nan() {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::civil::format_iso(d as i64))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    if let Some(RObject::List(items)) = heap.object(operands[0]).cloned() {
        // GNU's format.default list branch (src/library/base/R/format.R:31-44):
        // default trim = TRUE and justify = "none", format(unlist(xx), ...) per
        // element, and collapse each element's rendered vector with ", ".
        let mut extra_pairs: Vec<(ValueId, ValueId)> = Vec::new();
        let mut has_trim = false;
        let mut has_justify = false;
        let mut cursor = args;
        let mut pos_seen = 0usize;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            pos_seen += 1;
            if pos_seen > 1 {
                let tag_name = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                if let Some(control) = tag_name.as_deref().and_then(format_control_tag) {
                    if control == "trim" {
                        has_trim = true;
                    } else if control == "justify" {
                        has_justify = true;
                    }
                }
                let evaluated = eval(heap, interner, car, caller_env)?;
                let v = force_if_promise(heap, interner, evaluated)?;
                extra_pairs.push((v, tag));
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        if !has_trim {
            let trim_sym = interner.intern_symbol("trim");
            let trim_tag = evaluation::name_sym_obj(heap, interner, trim_sym);
            let trim_val = heap.alloc(RObject::Logical(vec![1]));
            extra_pairs.push((trim_val, trim_tag));
        }
        if !has_justify {
            let just_sym = interner.intern_symbol("justify");
            let just_tag = evaluation::name_sym_obj(heap, interner, just_sym);
            let just_val = heap.alloc(RObject::String(vec![interner.intern_string("none")]));
            extra_pairs.push((just_val, just_tag));
        }
        let mut extra_tail = ValueId::NIL;
        for &(val, tag) in extra_pairs.iter().rev() {
            let forced = heap.alloc(RObject::Promise {
                expr: ValueId::NIL,
                env: ValueId::NIL,
                value: val,
            });
            extra_tail = heap.alloc(RObject::Pairlist {
                car: forced,
                cdr: extra_tail,
                tag,
            });
        }
        let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(items.len());
        for item in items {
            let elem = if matches!(heap.object(item), Some(RObject::List(_))) {
                let forced_item = heap.alloc(RObject::Promise {
                    expr: ValueId::NIL,
                    env: ValueId::NIL,
                    value: item,
                });
                let unlist_arg = heap.alloc(RObject::Pairlist {
                    car: forced_item,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                call_primitive_inner(heap, interner, UNLIST, unlist_arg, caller_env)?
            } else {
                item
            };
            if elem == ValueId::NIL || matches!(heap.object(elem), Some(RObject::Nil)) {
                out.push(interner.intern_string("NULL"));
                continue;
            }
            let forced_elem = heap.alloc(RObject::Promise {
                expr: ValueId::NIL,
                env: ValueId::NIL,
                value: elem,
            });
            let sub_args = heap.alloc(RObject::Pairlist {
                car: forced_elem,
                cdr: extra_tail,
                tag: ValueId::NIL,
            });
            let formatted = format_builtin(heap, interner, sub_args, caller_env)?;
            let pieces = string_vec(heap, interner, formatted);
            let joined = pieces
                .iter()
                .map(|s| if s == "\0NA" { "NA" } else { s.as_str() })
                .collect::<Vec<_>>()
                .join(", ");
            out.push(interner.intern_string(&joined));
        }
        let result = heap.alloc(RObject::String(out));
        if let Some(names) = get_attrib(heap, interner, operands[0], "names") {
            return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
        }
        return Ok(result);
    }
    {
        let coerced = coerce_character(heap, interner, operands[0])?;
        // GNU's numeric-family justification exactly: real,
        // integer, logical and complex input right-justifies
        // every element to the vector's maximum rendered width —
        // NA rendering as the padded two letters exactly.
        // GNU's complex layout exactly: the real part right-
        // justifies to its vector width, the imaginary part to
        // its own — the sign position occupied by + for positive
        // imaginaries, the negative sign riding the digits.
        if let Some(RObject::Complex(zvals)) = heap.object(operands[0]) {
            let zvals = zvals.clone();
            let na_bits = r_core::object::NA_REAL_BITS;
            // GNU's formatComplex arrangement (R >= 4.4): the real parts
            // and the imaginary magnitudes format as two independent
            // formatReal vectors sharing the call's digits, nsmall and
            // scipen controls — nsmall widening the fixed decimal count
            // exactly as formatReal arranges.
            let mut digits = lookup_option(heap, interner, "digits")
                .and_then(|value| match heap.object(value) {
                    Some(RObject::Integer(vals)) => {
                        vals.first().copied().and_then(|d| usize::try_from(d).ok())
                    }
                    Some(RObject::Real(vals)) => vals
                        .first()
                        .and_then(|d| (!d.is_nan()).then_some(*d as usize)),
                    _ => None,
                })
                .unwrap_or(7)
                .clamp(1, 22);
            let mut trim = false;
            let mut width = 0;
            let mut nsmall = 0usize;
            let mut scientific_arg: Option<i32> = None;
            let mut cursor = args;
            let mut pos_seen = 0usize;
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                pos_seen += 1;
                if pos_seen > 1 {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, evaluated)?;
                    match tag_name.as_deref().and_then(format_control_tag) {
                        Some("trim") => trim = logical_scalar(heap, v),
                        Some("width") if v != ValueId::NIL => {
                            let requested = coercion::first_as_integer(heap, v);
                            if requested == r_core::object::NA_INTEGER {
                                return Err(EvalError::Condition(
                                    "invalid 'width' argument".into(),
                                )
                                .into());
                            }
                            width = requested.max(0) as usize;
                        }
                        Some("digits") => {
                            if let Some(RObject::Real(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                digits = (d as usize).clamp(1, 22);
                            }
                            if let Some(RObject::Integer(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                digits = (d as usize).clamp(1, 22);
                            }
                        }
                        Some("nsmall") => {
                            if let Some(RObject::Real(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                nsmall = (d as usize).min(20);
                            }
                            if let Some(RObject::Integer(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                nsmall = (d as usize).min(20);
                            }
                        }
                        Some("scientific") => {
                            scientific_arg = match heap.object(v) {
                                Some(RObject::Logical(vals)) => vals.first().and_then(|&x| {
                                    if x == r_core::object::NA_INTEGER {
                                        None
                                    } else if x != 0 {
                                        Some(-99)
                                    } else {
                                        Some(310)
                                    }
                                }),
                                Some(RObject::Integer(vals)) => vals
                                    .first()
                                    .and_then(|&x| (x != r_core::object::NA_INTEGER).then_some(x)),
                                Some(RObject::Real(vals)) => vals
                                    .first()
                                    .and_then(|&x| (!x.is_nan()).then_some(x as i32)),
                                _ => None,
                            };
                        }
                        _ => {}
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let session_scipen = heap
                .eval
                .options
                .iter()
                .find(|(name, _)| name == "scipen")
                .and_then(|(_, id)| match heap.object(*id) {
                    Some(RObject::Real(vals)) => vals.first().map(|x| *x as i32),
                    Some(RObject::Integer(vals)) => vals.first().copied(),
                    _ => None,
                })
                .unwrap_or(0);
            let scipen = scientific_arg.unwrap_or(session_scipen);
            // NA elements leave both width vectors entirely — GNU's
            // formatReal reads only the finite entries, the bare NA
            // padding into the combined width afterward.
            let finite: Vec<usize> = zvals
                .iter()
                .enumerate()
                .filter(|(_, z)| {
                    z.r.to_bits() != na_bits
                        && z.i.to_bits() != na_bits
                        && !z.r.is_nan()
                        && !z.i.is_nan()
                })
                .map(|(i, _)| i)
                .collect();
            let re_vals: Vec<f64> = finite.iter().map(|&i| zvals[i].r).collect();
            let im_vals: Vec<f64> = finite.iter().map(|&i| zvals[i].i.abs()).collect();
            let (wr, dr, er, _, _) = format_real_vector_params(&re_vals, digits, nsmall, scipen);
            let (wi, di, ei, _, _) = format_real_vector_params(&im_vals, digits, nsmall, scipen);
            let render_part = |v: f64, decimals: usize, exp_mode: i32| -> String {
                if v.to_bits() == na_bits {
                    "NA".to_string()
                } else if v.is_nan() {
                    "NaN".to_string()
                } else if v.is_infinite() {
                    if v > 0.0 {
                        "Inf".to_string()
                    } else {
                        "-Inf".to_string()
                    }
                } else if exp_mode != 0 {
                    r_core::print::encode_real(v, 0, decimals, 1)
                } else {
                    format!("{:.*}", decimals, if v == 0.0 { 0.0 } else { v })
                }
            };
            // The rendered widths never shrink below the Inf/NaN spellings
            // exactly as formatComplex's floor arranges — the NA bit
            // pattern itself counting as neither, its bare letters padded
            // into the combined width instead.
            // GNU formatComplex's floors are per-part exactly: the
            // real part borrowing width 4 only for its own -Inf and
            // 3 for its own NaN/Inf, the imaginary part 3 for its
            // own NaN/Inf either sign, the sign itself rendered
            // separately — never one part padding the other.
            let live = |v: f64| v.to_bits() != na_bits;
            let re_floor = if zvals.iter().any(|z| live(z.r) && z.r == f64::NEG_INFINITY) {
                4
            } else if zvals
                .iter()
                .any(|z| live(z.r) && (z.r.is_nan() || z.r.is_infinite()))
            {
                3
            } else {
                0
            };
            let im_floor = if zvals
                .iter()
                .any(|z| live(z.i) && (z.i.is_nan() || z.i.is_infinite()))
            {
                3
            } else {
                0
            };
            let wr = if trim {
                width
            } else {
                width.max(wr).max(re_floor)
            };
            let wi = if trim {
                width
            } else {
                width.max(wi).max(im_floor)
            };
            let total = wr
                .checked_add(wi)
                .and_then(|n| n.checked_add(2))
                .filter(|&n| n <= i32::MAX as usize)
                .ok_or(EvalError::TypeError("complex format width is too large"))?;
            heap.check_allocation(zvals.len(), total)?;
            let out: Vec<r_core::intern::InternedStr> = zvals
                .iter()
                .map(|z| {
                    // GNU's NA discipline exactly: either part
                    // NA-bits renders the whole element as the
                    // bare NA string right-justified to the full
                    // complex width — never part-wise NA text.
                    if z.r.to_bits() == na_bits || z.i.to_bits() == na_bits {
                        let pad = total.saturating_sub(2);
                        return interner.intern_string(&format!("{}NA", " ".repeat(pad)));
                    }
                    let re = render_part(z.r, dr, er);
                    let im_negative = z.i.is_sign_negative() && !z.i.is_nan();
                    let im = render_part(z.i.abs(), di, ei);
                    let re_pad = wr.saturating_sub(re.chars().count());
                    let im_pad = wi.saturating_sub(im.chars().count());
                    let sign = if im_negative { "-" } else { "+" };
                    interner.intern_string(&format!(
                        "{}{}{}{}{}i",
                        " ".repeat(re_pad),
                        re,
                        sign,
                        " ".repeat(im_pad),
                        im
                    ))
                })
                .collect();
            let formatted = heap.alloc(RObject::String(out));
            return format_preserve_geometry(heap, interner, operands[0], formatted);
        }
        // GNU's character lattice exactly as format.c — string
        // input padding through the justify arrangement exactly as
        // the width lattice arranges.
        if let Some(RObject::String(vals)) = heap.object(operands[0]) {
            let vals = vals.clone();
            let mut justify = "left".to_string();
            let mut na_encode = true;
            let mut width_arg: Option<usize> = None;
            let mut cursor = args;
            let mut pos_seen = 0usize;
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                pos_seen += 1;
                if pos_seen > 1 {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, evaluated)?;
                    match tag_name.as_deref().and_then(format_control_tag) {
                        Some("na.encode") => {
                            na_encode = gnu_boolean_scalar(heap, interner, v)?;
                        }
                        Some("justify") => {
                            if let Some(RObject::String(jv)) = heap.object(v)
                                && let Some(&j) = jv.first()
                            {
                                justify = interner.string_text(j).to_string();
                            }
                        }
                        Some("width") => {
                            if let Some(RObject::Real(wv)) = heap.object(v)
                                && let Some(&w) = wv.first()
                            {
                                width_arg = Some((w as usize).min(500));
                            }
                            if let Some(RObject::Integer(wv)) = heap.object(v)
                                && let Some(&w) = wv.first()
                            {
                                width_arg = Some((w as usize).min(500));
                            }
                        }
                        _ => {}
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let texts: Vec<String> = vals
                .iter()
                .map(|v| {
                    let t = interner.string_text(*v).to_string();
                    if t.starts_with('\0') {
                        "NA".to_string()
                    } else {
                        t
                    }
                })
                .collect();
            if justify != "none" {
                let natural = texts.iter().map(|t| t.chars().count()).max().unwrap_or(0);
                let width = width_arg.unwrap_or(0).max(natural);
                let out: Vec<r_core::intern::InternedStr> = texts
                    .iter()
                    .zip(&vals)
                    .map(|(t, id)| {
                        if !na_encode && interner.string_text(*id) == "\0NA" {
                            return *id;
                        }
                        let len = t.chars().count();
                        let pad = width.saturating_sub(len);
                        let rendered = match justify.as_str() {
                            "right" => format!("{}{}", " ".repeat(pad), t),
                            "centre" => {
                                let left_pad = pad / 2;
                                let right_pad = pad - left_pad;
                                format!("{}{}{}", " ".repeat(left_pad), t, " ".repeat(right_pad))
                            }
                            _ => format!("{}{}", t, " ".repeat(pad)),
                        };
                        interner.intern_string(&rendered)
                    })
                    .collect();
                let formatted = heap.alloc(RObject::String(out));
                return format_preserve_geometry(heap, interner, operands[0], formatted);
            }
            let out: Vec<r_core::intern::InternedStr> = texts
                .iter()
                .zip(&vals)
                .map(|(t, id)| {
                    if !na_encode && interner.string_text(*id) == "\0NA" {
                        *id
                    } else {
                        interner.intern_string(t)
                    }
                })
                .collect();
            let formatted = heap.alloc(RObject::String(out));
            return format_preserve_geometry(heap, interner, operands[0], formatted);
        }
        // GNU's logical lattice exactly as format.c — elements
        // rendering TRUE, FALSE and NA exactly as the string
        // arrangement arranges, right-justifying to the vector's
        // maximum width exactly as the numeric family arranges.
        if let Some(RObject::Logical(vals)) = heap.object(operands[0]).cloned() {
            let texts: Vec<String> = vals
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        "NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect();
            // formatLogical honors trim exactly as format.c: no common
            // field width when true, while an explicit width remains a
            // minimum field width in either mode.
            let mut trim_flag = false;
            let mut width_arg: Option<usize> = None;
            let mut cursor = args;
            let mut pos_seen = 0usize;
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                pos_seen += 1;
                if pos_seen > 1 {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, evaluated)?;
                    match tag_name.as_deref().and_then(format_control_tag) {
                        Some("trim") => trim_flag = logical_scalar(heap, v),
                        Some("width") => {
                            let width = match heap.object(v) {
                                Some(RObject::Real(vals)) => vals.first().map(|w| *w as usize),
                                Some(RObject::Integer(vals)) => {
                                    vals.first().and_then(|w| usize::try_from(*w).ok())
                                }
                                _ => None,
                            };
                            if let Some(width) = width {
                                width_arg = Some(width.min(500));
                            }
                        }
                        _ => {}
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let natural = texts.iter().map(|t| t.chars().count()).max().unwrap_or(0);
            let width = if trim_flag { 0 } else { natural }.max(width_arg.unwrap_or(0));
            let out: Vec<r_core::intern::InternedStr> = texts
                .iter()
                .map(|t| {
                    let pad = width.saturating_sub(t.chars().count());
                    interner.intern_string(&format!("{}{}", " ".repeat(pad), t))
                })
                .collect();
            let formatted = heap.alloc(RObject::String(out));
            return format_preserve_geometry(heap, interner, operands[0], formatted);
        }
        let numeric_family = matches!(
            heap.object(operands[0]),
            Some(RObject::Real(_)) | Some(RObject::Integer(_))
        );
        if numeric_family {
            // GNU's formatReal lattice exactly as format.c — the
            // vector deciding fixed versus scientific by width
            // comparison exactly as the arrangement arranges, the
            // decimal lattice unifying across the vector exactly as
            // the shared-width rendering arranges.
            let reals: Vec<f64> = match heap.object(operands[0]) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) => vals
                    .iter()
                    .map(|&v| {
                        if v == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v as f64
                        }
                    })
                    .collect(),
                Some(RObject::Logical(vals)) => vals
                    .iter()
                    .map(|&v| {
                        if v == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v as f64
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            // The argument lattice reading scientific, digits and
            // nsmall exactly as format.default arranges. GNU's digits
            // formal is NULL and resolves through getOption("digits") at
            // call time; only an explicitly supplied digits argument below
            // overrides that session value.
            let mut scientific_arg: Option<i32> = None;
            let mut digits = lookup_option(heap, interner, "digits")
                .and_then(|value| match heap.object(value) {
                    Some(RObject::Integer(vals)) => {
                        vals.first().copied().and_then(|d| usize::try_from(d).ok())
                    }
                    Some(RObject::Real(vals)) => vals
                        .first()
                        .and_then(|d| (!d.is_nan()).then_some(*d as usize)),
                    _ => None,
                })
                .unwrap_or(7)
                .clamp(1, 22);
            let mut nsmall = 0usize;
            let mut width_arg: Option<usize> = None;
            let mut trim_flag = false;
            let mut big_mark = String::new();
            let mut small_mark = String::new();
            let mut big_interval = 3usize;
            let mut small_interval = 5usize;
            let mut decimal_mark = lookup_option(heap, interner, "OutDec")
                .and_then(|opt| match heap.object(opt) {
                    Some(RObject::String(vals)) if !vals.is_empty() => {
                        let s = interner.string_text(vals[0]);
                        (s != "\0NA").then(|| s.to_string())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| ".".to_string());
            let mut zero_print: Option<String> = None;
            let mut drop0trailing = false;
            let mut cursor = args;
            let mut pos_seen = 0usize;
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                pos_seen += 1;
                if pos_seen > 1 {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, evaluated)?;
                    match tag_name.as_deref().and_then(format_control_tag) {
                        Some("scientific") => {
                            scientific_arg = match heap.object(v) {
                                Some(RObject::Logical(vals)) => vals.first().and_then(|&x| {
                                    if x == r_core::object::NA_INTEGER {
                                        None
                                    } else if x != 0 {
                                        Some(-99)
                                    } else {
                                        Some(310)
                                    }
                                }),
                                Some(RObject::Integer(vals)) => vals
                                    .first()
                                    .and_then(|&x| (x != r_core::object::NA_INTEGER).then_some(x)),
                                Some(RObject::Real(vals)) => vals
                                    .first()
                                    .and_then(|&x| (!x.is_nan()).then_some(x as i32)),
                                _ => None,
                            };
                        }
                        Some("digits") => {
                            if let Some(RObject::Real(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                digits = (d as usize).clamp(1, 22);
                            }
                            if let Some(RObject::Integer(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                digits = (d as usize).clamp(1, 22);
                            }
                        }
                        Some("nsmall") => {
                            if let Some(RObject::Real(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                nsmall = (d as usize).min(20);
                            }
                            if let Some(RObject::Integer(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                nsmall = (d as usize).min(20);
                            }
                        }
                        Some("trim") => {
                            trim_flag = logical_scalar(heap, v);
                        }
                        Some("width") => {
                            if let Some(RObject::Real(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                width_arg = Some((d as usize).min(500));
                            }
                            if let Some(RObject::Integer(vals)) = heap.object(v)
                                && let Some(&d) = vals.first()
                            {
                                width_arg = Some((d as usize).min(500));
                            }
                        }
                        Some("big.mark") => {
                            if let Some(RObject::String(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                big_mark = interner.string_text(m).to_string();
                            }
                        }
                        Some("small.mark") => {
                            if let Some(RObject::String(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                small_mark = interner.string_text(m).to_string();
                            }
                        }
                        Some("big.interval") => {
                            if let Some(RObject::Real(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                big_interval = (m as usize).max(1);
                            }
                            if let Some(RObject::Integer(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                big_interval = (m as usize).max(1);
                            }
                        }
                        Some("small.interval") => {
                            if let Some(RObject::Real(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                small_interval = (m as usize).max(1);
                            }
                            if let Some(RObject::Integer(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                small_interval = (m as usize).max(1);
                            }
                        }
                        Some("decimal.mark") => {
                            if let Some(RObject::String(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                decimal_mark = interner.string_text(m).to_string();
                            }
                        }
                        Some("zero.print") => {
                            if let Some(RObject::String(mv)) = heap.object(v)
                                && let Some(&m) = mv.first()
                            {
                                zero_print = Some(interner.string_text(m).to_string());
                            }
                        }
                        Some("drop0trailing") => {
                            if let Some(RObject::Logical(mv)) = heap.object(v) {
                                drop0trailing = mv.first().copied().unwrap_or(0) != 0;
                            }
                        }
                        _ => {}
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            // GNU's scientific argument is a scipen override, not a
            // boolean force flag: TRUE is -99, FALSE is 310, numeric
            // values ride through unchanged, and NA leaves the session
            // scipen untouched. formatReal then makes one width comparison
            // and scientific output keeps the significant-digit mantissa
            // decimals rather than the fixed-notation decimal count.
            let session_scipen = heap
                .eval
                .options
                .iter()
                .find(|(name, _)| name == "scipen")
                .and_then(|(_, id)| match heap.object(*id) {
                    Some(RObject::Real(vals)) => vals.first().map(|x| *x as i32),
                    Some(RObject::Integer(vals)) => vals.first().copied(),
                    _ => None,
                })
                .unwrap_or(0);
            let scipen = scientific_arg.unwrap_or(session_scipen);
            if decimal_mark.chars().count() > 1 {
                signal_warning(
                    heap,
                    interner,
                    "the decimal mark is more than one character wide; this will become an error",
                    caller_env,
                )?;
            } else if decimal_mark.is_empty() {
                signal_warning(
                    heap,
                    interner,
                    "the decimal mark is less than one character wide; this will become an error",
                    caller_env,
                )?;
            }
            let (mut width, decimals, exp_mode, _, _) =
                format_real_vector_params(&reals, digits, nsmall, scipen);
            let sci = exp_mode != 0;
            let na_bits = r_core::object::NA_REAL_BITS;
            let texts: Vec<String> = reals
                .iter()
                .map(|&v| {
                    if v.to_bits() == na_bits {
                        "NA".to_string()
                    } else if v.is_nan() {
                        "NaN".to_string()
                    } else if v.is_infinite() {
                        if v > 0.0 {
                            "Inf".to_string()
                        } else {
                            "-Inf".to_string()
                        }
                    } else if sci {
                        // GNU's EncodeReal0 scientific branch exactly:
                        // correctly-rounded printf digit generation with
                        // a signed at-least-two-digit exponent. Rust's
                        // floating-point formatting keeps subnormals in
                        // range, avoiding the old manual mantissa scaling
                        // underflow entirely.
                        r_core::print::encode_real(v, 0, decimals, 1)
                    } else {
                        // EncodeReal strips negative zero even in fixed notation.
                        format!("{:.*}", decimals, if v == 0.0 { 0.0 } else { v })
                    }
                })
                .collect();
            // trim suppresses common field width, but not an explicit minimum.
            width = if trim_flag {
                0
            } else {
                width.max(texts.iter().map(|t| t.chars().count()).max().unwrap_or(0))
            };
            width = width.max(width_arg.unwrap_or(0));
            let padded: Vec<String> = texts
                .iter()
                .map(|t| {
                    let pad = width.saturating_sub(t.chars().count());
                    format!("{}{}", " ".repeat(pad), t)
                })
                .collect();
            // GNU's prettyNum lattice exactly — the mark arrangements
            // post-processing the padded rendering exactly as
            // prettyNum arranges, preserve.width common re-padding
            // only when marking lengthened the strings exactly as
            // the arrangement arranges.
            let marked: Vec<String> = padded
                .iter()
                .map(|t| {
                    let is_number = t
                        .trim_start()
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit() || c == '-' || c == '+')
                        .unwrap_or(false);
                    if !is_number {
                        return t.clone();
                    }
                    // Sign and leading padding ride the integer part.
                    let lead_ws = t.len() - t.trim_start().len();
                    let (pad_part, body) = t.split_at(lead_ws);
                    let (sign, digits_body) = if body.starts_with('-') || body.starts_with('+') {
                        (&body[..1], &body[1..])
                    } else {
                        ("", body)
                    };
                    // Exponent parts never mark — splitting the
                    // mantissa arrangement exactly as GNU arranges.
                    let (mantissa, exponent) = match digits_body.find(['e', 'E']) {
                        Some(pos) => (&digits_body[..pos], &digits_body[pos..]),
                        None => (digits_body, ""),
                    };
                    let (bpart, apart) = match mantissa.find('.') {
                        Some(pos) => (&mantissa[..pos], &mantissa[pos + 1..]),
                        None => (mantissa, ""),
                    };
                    // big.mark inserting into the integer part
                    // exactly as the reversed group arrangement.
                    let bmarked = if !big_mark.is_empty()
                        && bpart.chars().filter(|c| c.is_ascii_digit()).count() > big_interval
                    {
                        let digits_only: Vec<char> = bpart.chars().collect();
                        let mut groups: Vec<String> = Vec::new();
                        let mut cur = String::new();
                        for (i, c) in digits_only.iter().rev().enumerate() {
                            if i > 0 && i % big_interval == 0 {
                                groups.push(cur.chars().rev().collect());
                                cur = String::new();
                            }
                            cur.push(*c);
                        }
                        groups.push(cur.chars().rev().collect());
                        groups.into_iter().rev().collect::<Vec<_>>().join(&big_mark)
                    } else {
                        bpart.to_string()
                    };
                    // small.mark inserting into the decimal part
                    // left-to-right exactly as the arrangement.
                    let amarked = if !small_mark.is_empty() && apart.len() > small_interval {
                        let mut out_a = String::new();
                        let chars: Vec<char> = apart.chars().collect();
                        for (i, c) in chars.iter().enumerate() {
                            if i > 0 && i % small_interval == 0 {
                                out_a.push_str(&small_mark);
                            }
                            out_a.push(*c);
                        }
                        out_a
                    } else {
                        apart.to_string()
                    };
                    // drop0trailing stripping matches GNU prettyNum: when the
                    // decimal part carries an exponent, strip only a zero
                    // exponent (`e[+-]0+$`) and keep fractional zeros intact;
                    // without an exponent, strip trailing zeros after the
                    // decimal point.
                    let (afinal, exp_final) = if drop0trailing {
                        if !exponent.is_empty() {
                            if !amarked.is_empty() {
                                let exp_bytes = exponent.as_bytes();
                                let is_zero_exp = exp_bytes.len() >= 3
                                    && matches!(exp_bytes[0], b'e' | b'E')
                                    && matches!(exp_bytes[1], b'+' | b'-')
                                    && exp_bytes[2..].iter().all(|b| *b == b'0');
                                if is_zero_exp {
                                    (amarked, "")
                                } else {
                                    (amarked, exponent)
                                }
                            } else {
                                (amarked, exponent)
                            }
                        } else {
                            (amarked.trim_end_matches('0').to_string(), exponent)
                        }
                    } else {
                        (amarked, exponent)
                    };
                    let mut rendered = if afinal.is_empty() {
                        format!("{}{}{}{}", pad_part, sign, bmarked, exp_final)
                    } else {
                        format!(
                            "{}{}{}{}{}{}",
                            pad_part, sign, bmarked, decimal_mark, afinal, exp_final
                        )
                    };
                    // zero.print substituting exactly as GNU arranges.
                    if let Some(zp) = &zero_print {
                        let trimmed = rendered.trim_start();
                        let is_zero = {
                            let stripped = trimmed.trim_start_matches('-').trim_start_matches('+');
                            !stripped.is_empty()
                                && stripped.chars().all(|c| c == '0' || c == '.' || c == ' ')
                                && stripped.contains('0')
                        };
                        if is_zero {
                            let sign_prefix = if trimmed.starts_with('-') { "-" } else { "" };
                            let lead = rendered.len() - trimmed.len();
                            rendered = format!("{}{}{}", " ".repeat(lead), sign_prefix, zp);
                        }
                    }
                    rendered
                })
                .collect();
            // preserve.width common exactly — re-padding when any
            // string lengthened beyond its printf arrangement.
            let lengthened = marked
                .iter()
                .zip(padded.iter())
                .any(|(m, p)| m.chars().count() > p.chars().count());
            let final_texts: Vec<String> = if lengthened {
                let maxw = marked.iter().map(|t| t.chars().count()).max().unwrap_or(0);
                marked
                    .iter()
                    .map(|t| {
                        let pad = maxw.saturating_sub(t.chars().count());
                        format!("{}{}", " ".repeat(pad), t)
                    })
                    .collect()
            } else {
                marked
            };
            let out: Vec<r_core::intern::InternedStr> = final_texts
                .iter()
                .map(|t| interner.intern_string(t))
                .collect();
            let formatted = heap.alloc(RObject::String(out));
            return format_preserve_geometry(heap, interner, operands[0], formatted);
        }
        Ok(coerced)
    }
}

/// Invoke base's print generic on an already-computed value through GNU's
/// PrintObjectS3 mask arrangement. The function object is resolved from the
/// base namespace rather than spelled as a user-visible symbol, so rebinding
/// `print` in the workspace does not hijack auto-printing or capture.output,
/// while S3 method lookup still begins in the mask and reaches user methods.
pub fn print_value_through_base_print(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let print_sym = interner.intern_symbol("print");
    let base = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .ok_or(EvalError::UnboundFunction("print".to_string()))?;
    let print_fun = r_core::env::lookup(heap, base, print_sym)
        .map(|(_, binding)| binding.value)
        .filter(|fun| matches!(heap.object(*fun), Some(RObject::Closure { .. })))
        .ok_or(EvalError::UnboundFunction("print".to_string()))?;
    roots.protect(print_fun);

    let xsym = interner.intern_symbol("x");
    let mask = roots.protect(r_core::env::new_environment(heap, caller_env));
    r_core::env::define(heap, mask, xsym, value)
        .map_err(|_| EvalError::UnboundVariable("x".to_string()))?;
    let xobj = roots.protect(heap.alloc(RObject::Symbol {
        name: xsym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let node = roots.protect(heap.alloc(RObject::Pairlist {
        car: xobj,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let call = roots.protect(heap.alloc(RObject::Language {
        car: print_fun,
        cdr: node,
        tag: ValueId::NIL,
    }));
    eval(heap, interner, call, mask)?;
    let nil = ValueId::NIL;
    let _ = r_core::env::define(heap, mask, xsym, nil);
    Ok(())
}

pub(crate) fn print_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let arguments = raw_args_tagged(heap, args);
    let mut named = arguments.iter().enumerate().filter(|(_, (_, tag))| {
        matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "x")
    });
    let receiver = named
        .next()
        .map(|(index, _)| index)
        .or_else(|| arguments.iter().position(|(_, tag)| *tag == ValueId::NIL))
        .ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))?;
    if named.next().is_some() {
        return Err(EvalError::TypeError(
            "formal argument \"x\" matched by multiple actual arguments",
        )
        .into());
    }
    let expr = arguments[receiver].0;
    let roots = heap.eval.eval_roots.frame();
    let value = eval(heap, interner, expr, caller_env)?;
    let source = roots.protect(force_if_promise(heap, interner, value)?);
    if let Some(class_attr) = get_attrib(heap, interner, source, "class") {
        let classes = string_vec(heap, interner, class_attr);
        for (class_index, cls) in classes.iter().enumerate() {
            // summaryDefault has a specialist printer in GNU's base
            // namespace. Until that closure migrates, the classed
            // fallthrough must not accidentally select print.table:
            // summaryDefault merely carries table as a secondary
            // class for layout heritage, and the default lattice
            // below implements the specialist's exact two-row shape.
            if cls == "table"
                && classes[..class_index]
                    .iter()
                    .any(|prior| prior == "summaryDefault")
            {
                break;
            }
            let method_name = format!("print.{cls}");
            let sym = interner.intern_symbol(&method_name);
            let mut method_found = r_core::env::lookup(heap, caller_env, sym)
                .and_then(|(_, binding)| force_if_promise(heap, interner, binding.value).ok())
                .filter(|m| matches!(heap.object(*m), Some(RObject::Closure { .. })));
            if method_found.is_none() {
                let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
                let mut namespaces: Vec<ValueId> = Vec::new();
                for name in [
                    "base",
                    "stats",
                    "graphics",
                    "grDevices",
                    "utils",
                    "datasets",
                    "methods",
                ] {
                    if let Some(&ns) = heap.packages.package_registry.get(name) {
                        namespaces.push(ns);
                    }
                }
                let mut extra: Vec<(&String, ValueId)> = heap
                    .packages
                    .package_registry
                    .iter()
                    .filter(|(k, _)| {
                        !matches!(
                            k.as_str(),
                            "base"
                                | "stats"
                                | "graphics"
                                | "grDevices"
                                | "utils"
                                | "datasets"
                                | "methods"
                        )
                    })
                    .map(|(k, &v)| (k, v))
                    .collect();
                extra.sort_by_key(|(k, _)| k.as_str());
                namespaces.extend(extra.into_iter().map(|(_, ns)| ns));
                for ns in namespaces {
                    if let Some(tb) = r_core::env::lookup_in_frame(heap, ns, table_sym)
                        && let Ok(table) = force_if_promise(heap, interner, tb.value)
                        && let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym)
                        && let Ok(m) = force_if_promise(heap, interner, binding.value)
                        && matches!(heap.object(m), Some(RObject::Closure { .. }))
                    {
                        method_found = Some(m);
                        break;
                    }
                }
            }
            if let Some(method) = method_found {
                // Forward the original expressions. Only x has been forced to select the method.
                let promise = heap.alloc(RObject::Promise {
                    expr,
                    env: caller_env,
                    value: source,
                });
                let mut node = ValueId::NIL;
                for (index, &(car, tag)) in arguments.iter().enumerate().rev() {
                    node = heap.alloc(RObject::Pairlist {
                        car: if index == receiver { promise } else { car },
                        cdr: node,
                        tag,
                    });
                }
                let remaining: Vec<String> = classes[class_index + 1..].to_vec();
                heap.eval
                    .s3_dispatch
                    .push(("print".to_string(), source, remaining));
                let result = dispatch::s3_apply_args_named(
                    heap,
                    interner,
                    method,
                    node,
                    caller_env,
                    Some(sym),
                );
                heap.eval.s3_dispatch.pop();
                let result = result?;
                return force_if_promise(heap, interner, result);
            }
        }
    }

    let mut digits_override: Option<i32> = None;
    let mut quote = true;
    let mut right = false;
    let mut print_gap = 1usize;
    let mut na_print: Option<String> = None;
    let mut max_print: Option<usize> = None;
    let mut width_override: Option<usize> = None;
    let mut positional = 1usize;
    for (index, &(car, tag)) in arguments.iter().enumerate() {
        if index == receiver {
            continue;
        }
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let logicalish = |v: ValueId| -> Option<bool> {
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
        let numberish = |v: ValueId| -> Option<f64> {
            match heap.object(v) {
                Some(RObject::Real(vals)) => vals.first().copied(),
                Some(RObject::Integer(vals)) => vals.first().map(|x| *x as f64),
                Some(RObject::Logical(vals)) => vals.first().map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        f64::NAN
                    } else {
                        *x as f64
                    }
                }),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("digits") => digits_override = numberish(value).map(|v| (v as i32).clamp(1, 22)),
            Some("quote") => quote = logicalish(value).unwrap_or(true),
            Some("right") => right = logicalish(value).unwrap_or(false),
            Some("print.gap") => print_gap = numberish(value).unwrap_or(1.0).max(0.0) as usize,
            Some("na.print") => na_print = string_operand(heap, interner, value),
            Some("max") => max_print = numberish(value).filter(|v| *v >= 0.0).map(|v| v as usize),
            Some("width") => {
                width_override = numberish(value).filter(|v| *v >= 1.0).map(|v| v as usize)
            }
            Some(_) => {}
            None => {
                if positional == 1 {
                    digits_override = numberish(value).map(|v| (v as i32).clamp(1, 22));
                } else if positional == 2 {
                    quote = logicalish(value).unwrap_or(true);
                } else if positional == 3 {
                    na_print = string_operand(heap, interner, value);
                } else if positional == 4 {
                    print_gap = numberish(value).unwrap_or(1.0).max(0.0) as usize;
                } else if positional == 5 {
                    right = logicalish(value).unwrap_or(false);
                } else if positional == 6 {
                    max_print = numberish(value).filter(|v| *v >= 0.0).map(|v| v as usize);
                } else if positional == 7 {
                    width_override = numberish(value).filter(|v| *v >= 1.0).map(|v| v as usize);
                }
                positional += 1;
            }
        }
    }
    recursive::render(
        heap,
        interner,
        source,
        caller_env,
        &recursive::PrintSettings {
            digits: digits_override,
            quote,
            right,
            gap: print_gap,
            na: na_print,
            max: max_print,
            width: width_override,
            class_blind: false,
            root_source_text: None,
            forward_args: ValueId::NIL,
        },
    )?;
    // GNU: print returns its argument invisibly.
    Ok(source)
}

fn printer_integer(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> Result<i32, RSignal> {
    let parsed = match heap.object(value) {
        Some(RObject::String(v)) => {
            let text = v.first().map(|x| names.string_text(*x)).unwrap_or("");
            if text == "\0NA" || text.is_empty() {
                return Ok(i32::MIN);
            }
            match parse_gnu_double(text) {
                Some(n) => Some(n),
                None => {
                    signal_warning(heap, names, "NAs introduced by coercion", env)?;
                    None
                }
            }
        }
        _ => first_real(heap, value).ok(),
    };
    Ok(parsed
        .filter(|x| x.is_finite() && *x > i32::MIN as f64 && *x <= i32::MAX as f64)
        .map_or(i32::MIN, |x| x as i32))
}

pub(super) fn prmatrix(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let vals = eval_args(heap, names, args, env, 6)?;
    let source = vals[0];
    let quote = printer_integer(heap, names, vals[3], env)? != 0;
    let right = printer_integer(heap, names, vals[4], env)? != 0;
    let na = if vals[5] == ValueId::NIL {
        None
    } else {
        let strings = string_vec(heap, names, vals[5]);
        Some(
            strings
                .into_iter()
                .next()
                .ok_or(EvalError::TypeError("invalid 'na.print' specification"))?,
        )
    };
    let mut labels = [ValueId::NIL; 2];
    let dims = get_attrib(heap, names, source, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .ok_or(EvalError::TypeError("a matrix is required"))?;
    for (i, lab) in labels.iter_mut().enumerate() {
        let n = vector_length(heap, vals[i + 1]).unwrap_or(0);
        if n == 0 {
            continue;
        }
        if !matches!(heap.object(vals[i + 1]), Some(RObject::String(_))) {
            return Err(EvalError::TypeError(if i == 0 {
                "invalid row labels"
            } else {
                "invalid column labels"
            })
            .into());
        }
        if n < dims[i] as usize {
            return Err(EvalError::TypeError(if i == 0 {
                "too few row labels"
            } else {
                "too few column labels"
            })
            .into());
        }
        *lab = vals[i + 1];
    }
    let dn = heap.alloc(RObject::List(labels.to_vec()));
    let display = copy_with_attrib(heap, names, source, "dimnames", dn)?;
    print_default_render(
        heap, names, display, None, quote, right, 1, na, None, None, true,
    );
    heap.eval.visible = false;
    Ok(source)
}

fn closure_source_text(heap: &Heap, names: &mut SymbolInterner, fun: ValueId) -> Option<String> {
    let reference = get_attrib(heap, names, fun, "srcref")?;
    let file = get_attrib(heap, names, reference, "srcfile")?;
    let Some(RObject::Integer(span)) = heap.object(reference) else {
        return None;
    };
    let [first, start, last, end, ..] = span.as_slice() else {
        return None;
    };
    let lines_sym = names.intern_symbol("lines");
    let id = r_core::env::lookup_in_frame(heap, file, lines_sym)?.value;
    let Some(RObject::String(lines)) = heap.object(id) else {
        return None;
    };
    let first = usize::try_from(*first).ok()?.checked_sub(1)?;
    let last = usize::try_from(*last).ok()?.checked_sub(1)?;
    let mut result = String::new();
    for (i, line) in lines.get(first..=last)?.iter().enumerate() {
        let text = names.string_text(*line);
        let from = if i == 0 {
            usize::try_from(*start).ok()?.checked_sub(1)?
        } else {
            0
        };
        let to = if first + i == last {
            usize::try_from(*end).ok()?
        } else {
            text.len()
        };
        if i != 0 {
            result.push('\n');
        }
        result.push_str(text.get(from..to)?);
    }
    Some(result)
}
