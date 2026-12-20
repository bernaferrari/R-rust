use super::*;

#[derive(Clone)]
pub struct ConvSpec {
    pub(super) zero_pad: bool,
    pub(super) plus: bool,
    pub(super) minus: bool,
    pub(super) space: bool,
    pub(super) alt: bool,
    pub(super) width: usize,
    pub(super) precision: Option<usize>,
    pub(super) conversion: char,
    pub(super) arg_index: Option<usize>,
    pub(super) width_star: bool,
    pub(super) precision_star: bool,
    pub(super) width_arg_index: Option<usize>,
    pub(super) precision_arg_index: Option<usize>,
    pub(super) raw: String,
}

/// Parse one sprintf format string into interleaved literals and
/// conversion specs. The grammar is GNU's printf syntax: optional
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
                width = width
                    .saturating_mul(10)
                    .saturating_add(usize::from(chars[pos] as u8 - b'0'));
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
                    prec = prec
                        .saturating_mul(10)
                        .saturating_add(usize::from(chars[pos] as u8 - b'0'));
                    pos += 1;
                }
                precision = Some(prec);
            }
        }
        let mut conversion = if pos < chars.len() {
            let c = chars[pos];
            pos += 1;
            c
        } else {
            '\0'
        };
        // GNU scans through unsupported specifiers until it reaches a
        // known conversion. A trailing %q has no conversion, while %q %d
        // reaches the type-specific invalid-format diagnostic below.
        if matches!(conversion, 'n' | 'q')
            && !chars[pos..].iter().any(|c| "diosfeEgGxXaA".contains(*c))
        {
            conversion = '\0';
            pos = chars.len();
        }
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
    // Arithmetic can quiet a missing real without changing its NA payload.
    // Recognize both forms before applying numeric format flags.
    let is_na_value = |heap: &Heap| -> bool {
        match heap.object(input) {
            Some(RObject::Real(values)) => values
                .get(i)
                .is_some_and(|&v| r_core::object::is_na_real(v)),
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
                // form exactly as the binary significand arranges.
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
                        let nibble = ((frac_bits >> (4 * digit)) & 0xf) as u8;
                        let hex = if nibble < 10 {
                            b'0' + nibble
                        } else {
                            b'a' + (nibble - 10)
                        };
                        frac.push(char::from(hex));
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
            // sign discipline. GNU's list handling exactly — elements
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

/// GNU util.c's .Internal(formatC(x, mode, width, digits, format, flag, i.strlen)).
/// The base R closure handles missing values, attributes, decimal marks
/// and zero replacement. Share the printf conversions with sprintf.
pub fn formatc_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let v = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 7, &roots)?;
    let input = v[0];
    let n = vector_length(heap, input).ok_or(EvalError::TypeError("'x' must be a vector"))?;
    let control = |id| match heap.object(id) {
        Some(RObject::String(strings)) if !strings.is_empty() => {
            Ok(interner.string_text(strings[0]))
        }
        _ => Err(EvalError::TypeError("invalid formatC argument")),
    };
    let mode = control(v[1])?;
    let width = first_as_integer(heap, v[2]);
    let digits = first_as_integer(heap, v[3]);
    let format = control(v[4])?;
    let flag = control(v[5])?;
    if !matches!(
        heap.object(input),
        Some(RObject::Real(_) | RObject::Integer(_))
    ) {
        return Err(EvalError::TypeError("unsupported type ").into());
    }
    if width == 0 {
        return Err(EvalError::TypeError("width cannot be zero").into());
    }
    if width == r_core::object::NA_INTEGER
        || digits.unsigned_abs() > 324
        || vector_length(heap, v[6]) != Some(n)
    {
        return Err(EvalError::TypeError("invalid formatC argument").into());
    }
    let conversion = match format {
        "d" if mode != "integer" => {
            return Err(
                EvalError::TypeError("'type' must be \"integer\" for  \"d\"-format").into(),
            );
        }
        "d" => 'd',
        _ if mode != "double" => {
            return Err(EvalError::TypeError("'type' must be \"real\" for this format").into());
        }
        "fg" => 'g',
        "e" | "E" | "g" | "G" | "f" => format.as_bytes()[0] as char,
        _ => return Err(EvalError::TypeError("invalid formatC argument").into()),
    };
    let fg = format == "fg";
    let precision = digits.unsigned_abs() as usize;
    let mut spec = ConvSpec {
        zero_pad: flag.contains('0'),
        plus: flag.contains('+'),
        minus: width < 0 || flag.contains('-'),
        space: flag.contains(' '),
        alt: flag.contains('#'),
        width: width.unsigned_abs() as usize,
        precision: Some(precision),
        conversion,
        arg_index: None,
        width_star: false,
        precision_star: false,
        width_arg_index: None,
        precision_arg_index: None,
        raw: String::new(),
    };
    // i.strlen is a C buffer estimate. Never trust it to size host allocations.
    let bytes = n
        .checked_mul(spec.width.saturating_add(8))
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(bytes, 1)?;
    if bytes > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let mut carry = None;
    for i in 0..n {
        let text = if fg {
            let Some(RObject::Real(values)) = heap.object(input) else {
                return Err(EvalError::TypeError("'type' must be \"real\" for this format").into());
            };
            let x = values[i];
            if x == 0.0 {
                "0".to_owned()
            } else if !x.is_finite() {
                return Err(EvalError::TypeError("invalid formatC argument").into());
            } else {
                // The fg hybrid uses fixed decimals for tiny numbers and
                // keeps all integral digits when g would choose e notation.
                let mut exponent = (x.abs().log10() + 1e-12).floor() as i32;
                if exponent == -4 && x.abs() < 1e-4 {
                    exponent = -5;
                }
                if exponent < -4 {
                    spec.conversion = 'f';
                    spec.width = 0;
                    spec.precision = Some((precision as i32 - 1 - exponent) as usize);
                    let mut fixed = format_spec(heap, interner, &spec, input, i);
                    if digits >= 0 {
                        fixed.truncate(fixed.trim_end_matches('0').len());
                    }
                    fixed
                } else {
                    spec.conversion = 'g';
                    spec.width = width.unsigned_abs() as usize;
                    let mut source = input;
                    let mut index = i;
                    if exponent > 0 {
                        let power = 10_f64.powi(exponent);
                        let rounded =
                            r_math::fprec::fround(x.abs() / power + 1e-12, precision as f64 - 1.0);
                        if rounded >= 10.0 {
                            exponent += 1;
                            source = *carry.get_or_insert_with(|| {
                                roots.protect(heap.alloc(RObject::Real(vec![0.0])))
                            });
                            if let Some(RObject::Real(v)) = heap.object_mut(source) {
                                v[0] = rounded * power;
                            }
                            index = 0;
                        }
                    }
                    spec.precision = Some(precision.max((exponent + 1).max(0) as usize));
                    format_spec(heap, interner, &spec, source, index)
                }
            }
        } else {
            format_spec(heap, interner, &spec, input, i)
        };
        out.push(interner.intern_string(&text));
    }
    Ok(heap.alloc(RObject::String(out)))
}
