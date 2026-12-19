use super::*;

/// `c(...)` — concatenation with GNU coercion. Arguments evaluate eagerly;
/// NULL operands drop out. All operands coerce to the highest type present
/// in the logical < integer < real < character hierarchy. Names are outside
/// the migration slice.
pub fn concat_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((expr, _, _)) = pairlist_parts(heap, args) else {
        return Ok(ValueId::NIL);
    };
    // Preserve the original expression for S3 dispatch and share its cached
    // value with the default concatenation and attribute handling.
    if expr == ValueId::MISSING {
        return Err(EvalError::Condition("argument 1 is empty".into()).into());
    }
    let (first, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    let args = if get_attrib(heap, interner, first, "class").is_some() {
        let probe = dispatch_or_eval_probe(heap, interner, "c", args, caller_env)?;
        if let Some(result) = probe.dispatched {
            return Ok(result);
        }
        probe.promised_args
    } else {
        args
    };
    roots.protect(args);
    let result = concat_primitive_inner(heap, interner, args, caller_env)?;
    if first != ValueId::NIL {
        if is_posixct_classed(heap, interner, first) && !is_posixct_classed(heap, interner, result)
        {
            let tz = get_attrib(heap, interner, first, "tzone");
            let class = heap.alloc(RObject::String(vec![
                interner.intern_string("POSIXct"),
                interner.intern_string("POSIXt"),
            ]));
            let stamped =
                copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from)?;
            return if let Some(tzv) = tz {
                copy_with_attrib(heap, interner, stamped, "tzone", tzv).map_err(RSignal::from)
            } else {
                Ok(stamped)
            };
        }
        if is_date_classed(heap, interner, first)
            && !is_posixct_classed(heap, interner, first)
            && !is_date_classed(heap, interner, result)
        {
            let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
            return copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from);
        }
    }
    Ok(result)
}

pub fn concat_primitive_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Variadic: evaluate and force every operand in the call, keeping each
    // operand's tag — tagged concatenation expands names across element
    // counts exactly as GNU.
    let roots = heap.eval.eval_roots.frame();
    let mut operands = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", operands.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        operands.push(roots.protect(materialize_operand(heap, forced)?));
        tags.push(tag_name);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }

    // GNU's datetime concatenation: the first operand's class method
    // governs — c.Date coerces POSIXct siblings down to days, c.POSIXct
    // lifts Date siblings to midnight seconds — and the result carries
    // the class exactly as the method dispatch arranges.
    let first_date = operands
        .first()
        .map(|v| is_date_classed(heap, interner, *v))
        .unwrap_or(false);
    let first_posix = operands
        .first()
        .map(|v| is_posixct_classed(heap, interner, *v))
        .unwrap_or(false);
    let _first_tzone = if first_posix {
        get_attrib(heap, interner, operands[0], "tzone")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    Some(interner.string_text(vals[0]).to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| "UTC".to_string())
    } else {
        "UTC".to_string()
    };
    if first_date || first_posix {
        operands = operands
            .into_iter()
            .map(|v| {
                let posix = is_posixct_classed(heap, interner, v);
                let date = is_date_classed(heap, interner, v);
                if first_date && posix {
                    let scaled: Vec<f64> = numeric_vector(heap, v)
                        .iter()
                        .map(|&x| {
                            if x.is_nan() {
                                x
                            } else {
                                (x as i64).div_euclid(86400) as f64
                            }
                        })
                        .collect();
                    heap.alloc(RObject::Real(scaled))
                } else if first_posix && date && !posix {
                    let scaled: Vec<f64> = numeric_vector(heap, v)
                        .iter()
                        .map(|&x| if x.is_nan() { x } else { x * 86400.0 })
                        .collect();
                    heap.alloc(RObject::Real(scaled))
                } else {
                    v
                }
            })
            .collect();
    }

    enum Flat {
        Raw(Vec<u8>),
        Logical(Vec<i32>),
        Integer(Vec<i32>),
        Real(Vec<f64>),
        Complex(Vec<r_core::object::RComplex>),
        String(Vec<r_core::intern::InternedStr>),
        List(Vec<ValueId>),
    }
    let mut flattened = Vec::new();
    let mut operand_lengths = Vec::new();
    let mut operand_meta: Vec<(Option<String>, Option<Vec<String>>)> = Vec::new();
    let mut rank = 0u8;
    // GNU's non-atomic fallback exactly — language, symbol and expression
    // operands cascading the whole concatenation to list or expression
    // form exactly as the arrangement arranges, atomic vectors unboxing
    // to scalar elements exactly as GNU arranges.
    let has_expression = operands
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::Expression(_))));
    for (operand, tag) in operands.iter().zip(tags.iter()) {
        // GNU's names sources ride per operand: the element names the
        // operand itself carries take precedence, with the call tag
        // filling the unnamed remainder exactly as bind.c arranges.
        let mut own_names =
            get_attrib(heap, interner, *operand, "names").map(|id| match heap.object(id) {
                Some(RObject::String(vals)) => vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            });
        // GNU's getAttrib(x, R_NamesSymbol) fallthrough exactly — a
        // one-dimensional array with no literal names attribute reads its
        // first dimnames entry as the names vector, so c() concatenating
        // a tapply lattice still carries the level names.
        let one_dimensional = matches!(
            get_attrib(heap, interner, *operand, "dim"),
            Some(dim) if matches!(
                heap.object(dim),
                Some(RObject::Integer(vals)) if vals.len() == 1
            ) || matches!(
                heap.object(dim),
                Some(RObject::Real(vals)) if vals.len() == 1
            )
        );
        let first_dimnames = if one_dimensional {
            match get_attrib(heap, interner, *operand, "dimnames") {
                Some(dn) => match heap.object(dn) {
                    Some(RObject::List(parts)) => {
                        parts.first().copied().filter(|part| *part != ValueId::NIL)
                    }
                    _ => None,
                },
                None => None,
            }
        } else {
            None
        };
        if own_names.as_ref().map(|n| n.is_empty()).unwrap_or(true)
            && let Some(first) = first_dimnames
            && let Some(RObject::String(vals)) = heap.object(first)
        {
            own_names = Some(
                vals.iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect::<Vec<_>>(),
            );
        }
        // GNU's NULL discipline exactly: both NIL representations drop
        // out of concatenation — the sentinel never reaching the object
        // match at all.
        if *operand == ValueId::NIL {
            continue;
        }
        // A formal class with vector storage contributes its elements.
        // A slot-only object contributes one element, leaving neighboring
        // operands (including named initialization arguments) intact.
        let flat = match heap.object(*operand) {
            None if *operand == ValueId::EMPTY_ENV => {
                rank = 6;
                operand_lengths.push(1);
                Flat::List(vec![*operand])
            }
            Some(RObject::Nil) => continue,
            Some(RObject::Raw(values)) => {
                operand_lengths.push(values.len());
                Flat::Raw(values.clone())
            }
            Some(RObject::Logical(values)) => {
                rank = rank.max(1);
                operand_lengths.push(values.len());
                Flat::Logical(values.clone())
            }
            Some(RObject::Integer(values)) => {
                rank = rank.max(2);
                operand_lengths.push(values.len());
                Flat::Integer(values.clone())
            }
            Some(RObject::Real(values)) => {
                rank = rank.max(3);
                operand_lengths.push(values.len());
                Flat::Real(values.clone())
            }
            Some(RObject::Complex(values)) => {
                rank = rank.max(4);
                operand_lengths.push(values.len());
                Flat::Complex(values.clone())
            }
            Some(RObject::String(values)) => {
                rank = rank.max(5);
                operand_lengths.push(values.len());
                Flat::String(values.clone())
            }
            // A list operand caps the hierarchy exactly as GNU's type
            // lattice arranges — everything concatenates as list elements
            // once any operand is recursive.
            Some(RObject::List(items) | RObject::Expression(items)) => {
                rank = rank.max(6);
                operand_lengths.push(items.len());
                Flat::List(items.clone())
            }
            Some(RObject::Pairlist { .. }) => {
                let mut values = Vec::new();
                let mut names = Vec::new();
                let mut node = *operand;
                while let Some((value, next, tag)) = pairlist_parts(heap, node) {
                    values.push(value);
                    names.push(match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_owned()
                        }
                        _ => String::new(),
                    });
                    node = next;
                }
                own_names = Some(names);
                rank = 6;
                operand_lengths.push(values.len());
                Flat::List(values)
            }
            Some(
                RObject::Language { .. }
                | RObject::Symbol { .. }
                | RObject::Closure { .. }
                | RObject::S4Object
                | RObject::Environment { .. }
                | RObject::External(_)
                | RObject::WeakRef { .. }
                | RObject::Primitive(_),
            ) => {
                rank = 6;
                operand_lengths.push(1);
                Flat::List(vec![*operand])
            }
            _ => {
                return Err(EvalError::TypeError("c() operands must be atomic vectors").into());
            }
        };
        operand_meta.push((tag.clone(), own_names));
        flattened.push(flat);
    }
    if flattened.is_empty() {
        return Ok(ValueId::NIL);
    }

    // GNU names expansion exactly as bind.c arranges: an operand's own
    // names attribute answers element names first; the call tag fills
    // unnamed elements — bare for length one, index-suffixed beyond —
    // and the attribute materializes only when a non-empty name exists.
    let attach_names = |heap: &mut Heap,
                        interner: &mut SymbolInterner,
                        value: ValueId|
     -> Result<ValueId, RSignal> {
        let mut names: Vec<String> = Vec::new();
        for ((tag, own), count) in operand_meta.iter().zip(operand_lengths.iter()) {
            for i in 0..*count {
                let own_name = own
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .cloned()
                    .unwrap_or_default();
                if !own_name.is_empty() {
                    names.push(own_name);
                } else if let Some(tag) = tag.as_deref().filter(|t| !t.is_empty()) {
                    if *count == 1 {
                        names.push(tag.to_string());
                    } else {
                        names.push(format!("{}{}", tag, i + 1));
                    }
                } else {
                    names.push(String::new());
                }
            }
        }
        if names.iter().all(|n| n.is_empty()) {
            return Ok(value);
        }
        let interned = names.iter().map(|n| interner.intern_string(n)).collect();
        let names_vec = heap.alloc(RObject::String(interned));
        copy_with_attrib(heap, interner, value, "names", names_vec).map_err(RSignal::from)
    };

    fn logicals_of(flat: &Flat) -> Vec<i32> {
        match flat {
            Flat::Raw(v) => v.iter().map(|&x| (x != 0) as i32).collect(),
            Flat::Logical(v) => v.clone(),
            _ => unreachable!("lower ranks coerce upward before extraction"),
        }
    }
    fn integers_of(flat: &Flat) -> Vec<i32> {
        match flat {
            Flat::Raw(v) => v.iter().map(|&x| x as i32).collect(),
            Flat::Logical(v) | Flat::Integer(v) => v.clone(),
            _ => unreachable!("lower ranks coerce upward before extraction"),
        }
    }
    fn reals_of(flat: &Flat) -> Vec<f64> {
        match flat {
            Flat::Logical(v) | Flat::Integer(v) => v
                .iter()
                .map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        *x as f64
                    }
                })
                .collect(),
            Flat::Real(v) => v.clone(),
            Flat::Raw(v) => v.iter().map(|&x| x as f64).collect(),
            _ => unreachable!("lower ranks coerce upward before extraction"),
        }
    }
    fn complexes_of(flat: &Flat) -> Vec<r_core::object::RComplex> {
        use r_core::object::RComplex;
        match flat {
            Flat::Complex(v) => v.clone(),
            // Real, integer and logical missing values contribute NA + 0i.
            // Only an existing complex input can supply a missing imaginary part.
            _ => reals_of(flat)
                .into_iter()
                .map(|r| RComplex { r, i: 0.0 })
                .collect(),
        }
    }
    fn raws_of(flat: &Flat) -> Vec<u8> {
        match flat {
            Flat::Raw(v) => v.clone(),
            _ => unreachable!("any higher operand raises the rank past raw"),
        }
    }

    match rank {
        6 => {
            // Every operand contributes its elements exactly as GNU —
            // lists pass through, atomic vectors unbox to scalar elements
            // one at a time.
            let mut out: Vec<ValueId> = Vec::new();
            for flat in &flattened {
                match flat {
                    Flat::List(items) => out.extend(items.iter().copied()),
                    Flat::Raw(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::Raw(vec![*v]))))
                    }
                    Flat::Logical(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::Logical(vec![*v]))))
                    }
                    Flat::Integer(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::Integer(vec![*v]))))
                    }
                    Flat::Real(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::Real(vec![*v]))))
                    }
                    Flat::Complex(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::Complex(vec![*v]))))
                    }
                    Flat::String(vals) => {
                        out.extend(vals.iter().map(|v| heap.alloc(RObject::String(vec![*v]))))
                    }
                }
            }
            let value = heap.alloc(if has_expression {
                RObject::Expression(out)
            } else {
                RObject::List(out)
            });
            attach_names(heap, interner, value)
        }
        0 => {
            let mut out = Vec::new();
            for flat in &flattened {
                out.extend(raws_of(flat));
            }
            let value = heap.alloc(RObject::Raw(out));
            attach_names(heap, interner, value)
        }
        1 => {
            let mut out = Vec::new();
            for flat in &flattened {
                out.extend(logicals_of(flat));
            }
            let value = heap.alloc(RObject::Logical(out));
            attach_names(heap, interner, value)
        }
        4 => {
            let mut out = Vec::new();
            for flat in &flattened {
                out.extend(complexes_of(flat));
            }
            let value = heap.alloc(RObject::Complex(out));
            attach_names(heap, interner, value)
        }
        2 => {
            let mut out = Vec::new();
            for flat in &flattened {
                out.extend(integers_of(flat));
            }
            let value = heap.alloc(RObject::Integer(out));
            attach_names(heap, interner, value)
        }
        3 => {
            let mut out = Vec::new();
            for flat in &flattened {
                out.extend(reals_of(flat));
            }
            let value = heap.alloc(RObject::Real(out));
            attach_names(heap, interner, value)
        }
        _ => {
            // Character coercion: every operand renders through its ASCII
            // element text, matching GNU's paste-style coercion for the
            // atomic numeric types in the migration slice.
            let mut out = Vec::new();
            for flat in flattened {
                match flat {
                    Flat::List(_) => unreachable!("a list operand raises the rank past character"),
                    Flat::String(values) => out.extend(values),
                    Flat::Logical(values) => {
                        for v in values {
                            let text = if v == r_core::object::NA_INTEGER {
                                // GNU: NA coerces to NA_character_ — the
                                // missing sentinel, never the literal text.
                                "\0NA".to_string()
                            } else if v != 0 {
                                "TRUE".to_string()
                            } else {
                                "FALSE".to_string()
                            };
                            out.push(interner.intern_string(&text));
                        }
                    }
                    Flat::Integer(values) => {
                        for v in values {
                            let text = if v == r_core::object::NA_INTEGER {
                                "\0NA".to_string()
                            } else {
                                v.to_string()
                            };
                            out.push(interner.intern_string(&text));
                        }
                    }
                    Flat::Real(values) => {
                        for v in values {
                            let text = if v.to_bits() == r_core::object::NA_REAL_BITS {
                                "\0NA".to_string()
                            } else if v.fract() == 0.0 && v.abs() < 1e15 {
                                format!("{}", v as i64)
                            } else {
                                format!("{v}")
                            };
                            out.push(interner.intern_string(&text));
                        }
                    }
                    Flat::Complex(values) => {
                        for z in values {
                            out.push(interner.intern_string(&r_core::print::format_complex(z)));
                        }
                    }
                    Flat::Raw(values) => {
                        for v in values {
                            out.push(interner.intern_string(&format!("{v:02x}")));
                        }
                    }
                }
            }
            let value = heap.alloc(RObject::String(out));
            attach_names(heap, interner, value)
        }
    }
}
