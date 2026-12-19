use super::print_default::printer_integer;
use super::*;

/// format() returns a character payload but keeps the input's vector
/// geometry exactly as GNU's format.default: names for vectors and dim +
/// dimnames for matrices/arrays ride the formatted result, while class is
/// deliberately not carried across.
pub(super) fn format_preserve_geometry(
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

pub(super) fn format_digits(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<usize, RSignal> {
    let digits = printer_integer(heap, interner, value, caller_env)?;
    if !(1..=22).contains(&digits) {
        return Err(
            EvalError::Condition(format!("invalid value {digits} for 'digits' argument")).into(),
        );
    }
    Ok(digits as usize)
}

pub(super) struct FormatControlMatcher {
    trim_named: bool,
    digits_named: bool,
    unnamed: usize,
}

impl FormatControlMatcher {
    fn new(heap: &Heap, interner: &SymbolInterner, args: ValueId) -> Self {
        let mut cursor = args;
        let mut trim_named = false;
        let mut digits_named = false;
        while let Some((_, next, tag)) = pairlist_parts(heap, cursor) {
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                match format_control_tag(interner.symbol_name(*name)) {
                    Some("trim") => trim_named = true,
                    Some("digits") => digits_named = true,
                    _ => {}
                }
            }
            cursor = next;
        }
        Self {
            trim_named,
            digits_named,
            unnamed: 0,
        }
    }

    pub(super) fn match_tag(&mut self, name: Option<&str>) -> Option<&'static str> {
        if let Some(name) = name {
            return format_control_tag(name);
        }
        self.unnamed += 1;
        (!self.digits_named && self.unnamed == if self.trim_named { 1 } else { 2 })
            .then_some("digits")
    }
}

pub(in crate::primitives) fn format_builtin(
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
    // The simplified internal wrapper forwards ... unchanged. Match
    // the positional digits argument after explicitly tagged controls.
    let mut control = FormatControlMatcher::new(heap, interner, args);
    let coerced = coerce_character(heap, interner, operands[0])?;
    if matches!(heap.object(operands[0]), Some(RObject::Complex(_))) {
        return format_complex(heap, interner, operands[0], args, caller_env, &mut control);
    }
    if matches!(heap.object(operands[0]), Some(RObject::String(_))) {
        return format_string(heap, interner, operands[0], args, caller_env, &mut control);
    }
    if matches!(heap.object(operands[0]), Some(RObject::Logical(_))) {
        return format_logical(heap, interner, operands[0], args, caller_env, &mut control);
    }
    let numeric_family = matches!(
        heap.object(operands[0]),
        Some(RObject::Real(_)) | Some(RObject::Integer(_))
    );
    if numeric_family {
        return super::format_real::format_numeric(
            heap,
            interner,
            operands[0],
            args,
            caller_env,
            &mut control,
        );
    }
    format_preserve_geometry(heap, interner, operands[0], coerced)
}

/// GNU's complex layout exactly: the real part right-
/// justifies to its vector width, the imaginary part to
/// its own — the sign position occupied by + for positive
/// imaginaries, the negative sign riding the digits.
fn format_complex(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    args: ValueId,
    caller_env: ValueId,
    control: &mut FormatControlMatcher,
) -> EvalResult {
    let Some(RObject::Complex(zvals)) = heap.object(source) else {
        unreachable!()
    };
    let zvals = zvals.clone();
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
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            match control.match_tag(tag_name.as_deref()) {
                Some("trim") => trim = logical_scalar(heap, v),
                Some("width") if v != ValueId::NIL => {
                    let requested = coercion::first_as_integer(heap, v);
                    if requested == r_core::object::NA_INTEGER {
                        return Err(EvalError::Condition("invalid 'width' argument".into()).into());
                    }
                    width = requested.max(0) as usize;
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
        .filter(|(_, z)| !z.r.is_nan() && !z.i.is_nan())
        .map(|(i, _)| i)
        .collect();
    let re_vals: Vec<f64> = finite.iter().map(|&i| zvals[i].r).collect();
    let im_vals: Vec<f64> = finite.iter().map(|&i| zvals[i].i.abs()).collect();
    let (wr, dr, er, _, _) = format_real_vector_params(&re_vals, digits, nsmall, scipen);
    let (wi, di, ei, _, _) = format_real_vector_params(&im_vals, digits, nsmall, scipen);
    let render_part = |v: f64, decimals: usize, exp_mode: i32| -> String {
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
    let live = |v: f64| !r_core::object::is_na_real(v);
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
            if r_core::object::is_na_real(z.r) || r_core::object::is_na_real(z.i) {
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
    format_preserve_geometry(heap, interner, source, formatted)
}

/// GNU's character formatting exactly as format.c — string
/// input padding through the justify arrangement exactly as
/// the width calculation arranges.
fn format_string(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    args: ValueId,
    caller_env: ValueId,
    control: &mut FormatControlMatcher,
) -> EvalResult {
    let Some(RObject::String(vals)) = heap.object(source) else {
        unreachable!()
    };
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
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            match control.match_tag(tag_name.as_deref()) {
                Some("digits") if v != ValueId::NIL => {
                    format_digits(heap, interner, v, caller_env)?;
                }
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
    let native = heap.io.native_encoding;
    let items: Vec<(Vec<u8>, r_core::intern::EncMark)> = vals
        .iter()
        .map(|v| {
            let bytes = interner.string_bytes(*v);
            let mark = interner.enc_mark(*v);
            if bytes.starts_with(b"\0") {
                (b"NA".to_vec(), r_core::intern::EncMark::Unknown)
            } else {
                (bytes.to_vec(), mark)
            }
        })
        .collect();
    let byte_width = |bytes: &[u8], mark: r_core::intern::EncMark| -> usize {
        if mark == r_core::intern::EncMark::Utf8 || native == r_core::locale::NativeEncoding::Utf8 {
            std::str::from_utf8(bytes).map_or_else(
                |_| String::from_utf8_lossy(bytes).chars().count(),
                |s| s.chars().count(),
            )
        } else {
            bytes.iter().map(|&b| if b < 0x80 { 1 } else { 4 }).sum()
        }
    };
    if justify != "none" {
        let natural = items
            .iter()
            .map(|(b, m)| byte_width(b, *m))
            .max()
            .unwrap_or(0);
        let width = width_arg.unwrap_or(0).max(natural);
        let out: Vec<r_core::intern::InternedStr> = items
            .iter()
            .zip(&vals)
            .map(|((b, m), id)| {
                if !na_encode && interner.string_bytes(*id) == b"\0NA" {
                    return *id;
                }
                let len = byte_width(b, *m);
                let pad = width.saturating_sub(len);
                let mut rendered = Vec::with_capacity(b.len() + pad);
                match justify.as_str() {
                    "right" => {
                        rendered.resize(pad, b' ');
                        rendered.extend_from_slice(b);
                    }
                    "centre" => {
                        let left_pad = pad / 2;
                        let right_pad = pad - left_pad;
                        rendered.resize(left_pad, b' ');
                        rendered.extend_from_slice(b);
                        rendered.resize(left_pad + b.len() + right_pad, b' ');
                    }
                    _ => {
                        rendered.extend_from_slice(b);
                        rendered.resize(b.len() + pad, b' ');
                    }
                }
                interner.intern_bytes_marked(&rendered, *m)
            })
            .collect();
        let formatted = heap.alloc(RObject::String(out));
        return format_preserve_geometry(heap, interner, source, formatted);
    }
    let out: Vec<r_core::intern::InternedStr> = items
        .iter()
        .zip(&vals)
        .map(|((b, m), id)| {
            if !na_encode && interner.string_bytes(*id) == b"\0NA" {
                *id
            } else {
                interner.intern_bytes_marked(b, *m)
            }
        })
        .collect();
    let formatted = heap.alloc(RObject::String(out));
    format_preserve_geometry(heap, interner, source, formatted)
}

/// GNU's logical formatting exactly as format.c — elements
/// rendering TRUE, FALSE and NA exactly as the string
/// arrangement arranges, right-justifying to the vector's
/// maximum width exactly as the numeric family arranges.
fn format_logical(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    args: ValueId,
    caller_env: ValueId,
    control: &mut FormatControlMatcher,
) -> EvalResult {
    let Some(RObject::Logical(vals)) = heap.object(source).cloned() else {
        unreachable!()
    };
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
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            match control.match_tag(tag_name.as_deref()) {
                Some("digits") if v != ValueId::NIL => {
                    format_digits(heap, interner, v, caller_env)?;
                }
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
    format_preserve_geometry(heap, interner, source, formatted)
}
