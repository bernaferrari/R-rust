use super::*;

/// Prepare escaped fields and their widths before encodeString adds padding.
pub(in crate::primitives) fn encode_string_fields(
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
    let len = strings.len();
    let entry_bytes = size_of::<r_core::intern::InternedStr>() + 2 * size_of::<i32>();
    heap.check_allocation(len, entry_bytes)?;
    let mut fields = Vec::new();
    let mut widths = Vec::new();
    let mut measured = Vec::new();
    let too_large = |_| EvalError::TypeError("allocation is too large");
    fields.try_reserve_exact(len).map_err(too_large)?;
    widths.try_reserve_exact(len).map_err(too_large)?;
    measured.try_reserve_exact(len).map_err(too_large)?;
    let shape = heap.reserve_diagnostic(len * entry_bytes)?;
    for i in 0..len {
        let Some(RObject::String(strings)) = heap.object(operands[0]) else {
            unreachable!()
        };
        let id = strings[i];
        let (field, width, automatic) =
            r_core::print::encode_string_field(interner, id, quote, heap.io.native_encoding);
        let mark = match interner.enc_mark(id) {
            r_core::intern::EncMark::Utf8 => r_core::intern::EncMark::Utf8,
            _ => r_core::intern::EncMark::Unknown,
        };
        fields.push(interner.intern_bytes_marked_checked(
            heap,
            field.as_bytes(),
            mark,
            field.capacity(),
        )?);
        widths.push(i32::try_from(width).map_err(|_| EvalError::TypeError("field too wide"))?);
        measured
            .push(i32::try_from(automatic).map_err(|_| EvalError::TypeError("field too wide"))?);
    }
    drop(shape);
    let fields = heap.alloc(RObject::String(fields));
    let widths = heap.alloc(RObject::Integer(widths));
    let measured = heap.alloc(RObject::Integer(measured));
    Ok(heap.alloc(RObject::List(vec![fields, widths, measured])))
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
/// option store because the shared vector formatter reads it, installed only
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
    use_source: bool,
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
    let source_value = heap.alloc(RObject::Logical(vec![if use_source { 1 } else { 0 }]));
    let old_use_source = install_print_option(heap, "print.use_source", source_value);
    let text = r_core::print::format_value_with_array_options(
        heap, interner, source, quote, right, print_gap,
    );
    restore_print_option(heap, "print.use_source", old_use_source);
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
/// do_printdefault's isNull check arranges: absent, NULL, and the missing
/// sentinel all count as no-entry, everything else validates.
fn print_entry_present(heap: &Heap, value: ValueId) -> bool {
    value != ValueId::NIL
        && value != ValueId::MISSING
        && !matches!(heap.object(value), Some(RObject::Nil))
}

/// Logical coercion of a print-control operand exactly as do_printdefault's
/// asLogical path: NULL, an empty vector, NA, or a non-coercible value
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
/// advancePrintArgs logic: the eight formal controls are forwarded only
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
/// missingness vector. The validation logic is exact; formatting shares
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

    // Rendering attributes separately detaches the class and slots. An
    // S4 closure needs them while deparsing its new(...) constructor.
    let root_source_text = if matches!(heap.object(source), Some(RObject::Closure { .. })) {
        if use_source && let Some(text) = closure_source_text(heap, interner, source) {
            Some(text)
        } else if heap.get(source).is_some_and(|slot| slot.flags.s4()) {
            use r_core::print::{DEFAULT_DEPARSE_OPTS, SHOWATTRIBUTES, try_deparse_with_control};
            Some(try_deparse_with_control(
                heap,
                interner,
                source,
                DEFAULT_DEPARSE_OPTS & !SHOWATTRIBUTES,
            )?)
        } else {
            None
        }
    } else {
        None
    };
    let contains_float = matches!(
        heap.object(source),
        Some(RObject::Real(v)) if !v.is_empty()
    ) || matches!(
        heap.object(source),
        Some(RObject::Complex(v)) if !v.is_empty()
    );
    if contains_float
        && let Some(RObject::String(vals)) =
            lookup_option(heap, interner, "OutDec").and_then(|id| heap.object(id))
        && let Some(&first) = vals.first()
    {
        let decimal_mark = interner.string_text(first).to_owned();
        super::format_real::warn_illegal_outdec(heap, interner, &decimal_mark, caller_env)?;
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
            class_blind: true,
            use_source,
            root_source_text,
            forward_args,
        },
    )?;
    heap.eval.visible = false;
    Ok(source)
}

pub(super) fn printer_integer(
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
