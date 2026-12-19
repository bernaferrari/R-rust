use super::*;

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
        let forced = materialize_operand(heap, forced)?;
        // GNU's pairlist lattice exactly — elements unchaining to the
        // list arrangement exactly as the coercion arranges.
        let converted = if matches!(heap.object(forced), Some(RObject::Pairlist { .. })) {
            let mut items: Vec<ValueId> = Vec::new();
            let mut cursor = forced;
            let limit = heap.live_count();
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                if items.len() >= limit {
                    return Err(EvalError::TypeError("cyclic pairlist").into());
                }
                items.push(*car);
                cursor = *cdr;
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
        let mut text = Vec::new();
        // Sequential conversion arguments advance independently of explicit
        // positional references exactly as GNU's sprintf lattice arranges:
        // `%1$s %s` therefore reads the first argument twice.
        let mut input_index = 0usize;
        for piece in &pieces {
            match piece {
                Ok(lit) => text.extend_from_slice(lit.as_bytes()),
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
                            if r_core::object::is_na_real(*v) {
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
                    if spec.conversion == 's' {
                        let sid = match heap.object(input) {
                            Some(RObject::String(values)) if !values.is_empty() => {
                                Some(values[i % values.len()])
                            }
                            _ => None,
                        };
                        // Non-character operands reach printf after coercion.
                        // Apply width and precision only to their final bytes.
                        let coerced = sid.is_none().then(|| {
                            let mut plain = spec.clone();
                            plain.precision = None;
                            plain.width = 0;
                            format_spec(heap, interner, &plain, input, i)
                        });
                        let native = heap.io.native_encoding;
                        let target = if mark == EncMark::Utf8 {
                            r_core::locale::NativeEncoding::Utf8
                        } else {
                            native
                        };
                        let visit = |names: &SymbolInterner,
                                     emit: &mut dyn FnMut(&[u8])|
                         -> Result<(), EvalError> {
                            if let Some(sid) = sid {
                                let bytes = names.string_bytes(sid);
                                if bytes == b"\0NA" {
                                    emit(b"NA");
                                } else {
                                    native_encoding::visit_translation(
                                        bytes,
                                        names.enc_mark(sid),
                                        native,
                                        target,
                                        emit,
                                    )?;
                                }
                            } else if let Some(s) = &coerced {
                                emit(s.as_bytes());
                            }
                            Ok(())
                        };
                        let mut available = 0usize;
                        visit(interner, &mut |piece| {
                            available = available.saturating_add(piece.len())
                        })?;
                        let size = spec.precision.unwrap_or(available).min(available);
                        let field = size.max(spec.width);
                        // Bare %s bypasses GNU's fixed snprintf scratch buffer.
                        if spec.width != 0 || spec.precision.is_some() {
                            if available > 8192 {
                                signal_warning(
                                    heap,
                                    interner,
                                    "likely truncation of character string to 8191 characters",
                                    caller_env,
                                )?;
                            }
                            if field > 8192 {
                                return Err(EvalError::Condition(format!(
                                    "required resulting string length {field} is greater than maximal 8192"
                                )).into());
                            }
                        }
                        heap.check_allocation(text.len().saturating_add(field), 1)?;
                        text.try_reserve_exact(field)
                            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                        let padding = field - size;
                        if !spec.minus {
                            text.resize(
                                text.len() + padding,
                                if spec.zero_pad { b'0' } else { b' ' },
                            );
                        }
                        let mut remaining = size;
                        visit(interner, &mut |piece| {
                            let n = remaining.min(piece.len());
                            text.extend_from_slice(&piece[..n]);
                            remaining -= n;
                        })?;
                        if spec.minus {
                            text.resize(text.len() + padding, b' ');
                        }
                    } else {
                        text.extend_from_slice(
                            format_spec(heap, interner, &spec, input, i).as_bytes(),
                        );
                    }
                }
            }
        }
        results.push(interner.intern_bytes_marked_checked(heap, &text, mark, text.capacity())?);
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
