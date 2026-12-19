use super::format::{FormatControlMatcher, format_digits, format_preserve_geometry};
use super::*;

pub(super) fn warn_illegal_outdec(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    decimal_mark: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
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
    Ok(())
}

/// GNU's formatReal logic exactly as format.c — the
/// vector deciding fixed versus scientific by width
/// comparison exactly as the arrangement arranges, the
/// decimal count unifying across the vector exactly as
/// the shared-width rendering arranges.
pub(super) fn format_numeric(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    args: ValueId,
    caller_env: ValueId,
    control: &mut FormatControlMatcher,
) -> EvalResult {
    let reals: Vec<f64> = match heap.object(source) {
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
    // The argument handling reading scientific, digits and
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
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            match control.match_tag(tag_name.as_deref()) {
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
                Some("digits") if v != ValueId::NIL => {
                    digits = format_digits(heap, interner, v, caller_env)?;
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
    warn_illegal_outdec(heap, interner, &decimal_mark, caller_env)?;
    let (mut width, decimals, exp_mode, _, _) =
        format_real_vector_params(&reals, digits, nsmall, scipen);
    let sci = exp_mode != 0;
    let texts: Vec<String> = reals
        .iter()
        .map(|&v| {
            if r_core::object::is_na_real(v) {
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
    // GNU's prettyNum formatting exactly — the mark arrangements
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
    format_preserve_geometry(heap, interner, source, formatted)
}
