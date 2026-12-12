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

/// `length(x)` — element count as a length-one integer, GNU exactly for
/// atomic and list vectors.
pub fn length_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = [roots.protect(types::metadata_operand(heap, interner, args, caller_env)?)];
    // GNU's internal genericity exactly as do_length arranges: a classed
    // object dispatches `length.<class>` when the method resolves — the
    // POSIXlt lattice reading its time-point count through the method
    // rather than the underlying component list — unclassed objects and
    // methodless classes falling through to the primitive measurement.
    // The strict argument evaluates once before the probe exactly as GNU's
    // single evaluation arranges.
    let s4_args = match pairlist_parts(heap, args) {
        Some((_, cdr, tag)) => {
            // length is a GNU builtin: the object cell reaching do_length is
            // the already-evaluated value rather than the source expression.
            // Forwarding that value keeps side-effecting object expressions
            // single-evaluated and makes substitute(x) in an S4 method read
            // the value exactly as the internal generic's dispatch arranges.
            heap.alloc(RObject::Pairlist {
                car: operands[0],
                cdr,
                tag,
            })
        }
        None => args,
    };
    if let Some(result) =
        s4::dispatch_primitive(heap, interner, LENGTH, operands[0], s4_args, caller_env)?
    {
        return Ok(result);
    }
    if let Some(result) =
        try_method_dispatch_evaluated(heap, interner, "length", args, &operands, caller_env)?
    {
        return Ok(result);
    }
    let len = storage_length(heap, operands[0])?;
    if let Ok(n) = i32::try_from(len) {
        Ok(heap.alloc(RObject::Integer(vec![n])))
    } else {
        Ok(heap.alloc(RObject::Real(vec![len as f64])))
    }
}

fn storage_length(heap: &Heap, source: ValueId) -> Result<usize, RSignal> {
    if source == ValueId::NIL {
        return Ok(0);
    }
    if source == ValueId::EMPTY_ENV {
        return Ok(0);
    }
    let length = match heap.object(source) {
        Some(RObject::Altrep(provider)) => provider.len(),
        Some(RObject::Logical(v)) => v.len(),
        Some(RObject::Integer(v)) => v.len(),
        Some(RObject::Real(v)) => v.len(),
        Some(RObject::Complex(v)) => v.len(),
        Some(RObject::String(v)) => v.len(),
        Some(RObject::Raw(v)) => v.len(),
        Some(RObject::List(v)) => v.len(),
        Some(RObject::Expression(v)) => v.len(),
        // GNU measures a symbol, closure, primitive, S4, external ptr, weak ref,
        // bytecode, or promise as length 1; environments measure their frame
        // occupancy (the empty environment consequently reports zero).
        Some(RObject::Symbol { .. })
        | Some(RObject::Closure { .. })
        | Some(RObject::Primitive(_))
        | Some(RObject::S4Object)
        | Some(RObject::External(_))
        | Some(RObject::WeakRef { .. })
        | Some(RObject::Bytecode(_))
        | Some(RObject::Promise { .. }) => 1,
        Some(RObject::Environment { frame, .. }) => match frame {
            r_core::object::EnvFrame::Empty => 0,
            r_core::object::EnvFrame::Single(_) => 1,
            r_core::object::EnvFrame::List(bindings) => bindings.as_slice().len(),
            r_core::object::EnvFrame::Hash(map) => map.entries().count(),
        },

        Some(RObject::Nil) => 0,
        // GNU: length of a pairlist counts the chain nodes.
        Some(RObject::Pairlist { .. }) => {
            let mut count = 0usize;
            let mut cursor = source;
            for _ in 0..100_000 {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr: next, .. }) if count < 100_000 => {
                        count += 1;
                        cursor = *next;
                    }
                    _ => break,
                }
                if cursor == ValueId::NIL {
                    break;
                }
            }
            count
        }
        // GNU: length of a call counts the operator plus every argument.
        Some(RObject::Language { cdr, .. }) => {
            let mut count = 1usize;
            let mut cursor = *cdr;
            for _ in 0..100_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr: next, .. }) => {
                        count += 1;
                        cursor = *next;
                    }
                    _ => break,
                }
            }
            count
        }
        // GNU's null extent exactly: the empty object measures zero.
        None if source == ValueId::NIL => 0usize,
        _ => return Err(EvalError::TypeError("length requires a vector").into()),
    };
    Ok(length)
}

/// `from:to` — unit-step sequence, ascending or descending, inclusive of
/// `to` when it lands exactly. Integer when both operands are integer,
/// real otherwise — GNU's documented behaviour for the slice.
pub fn colon_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's factor interaction exactly as `?.` arranges: colon between
    // factors crosses them — the first factor's levels varying slowest,
    // pair names joined through the colon separator, NA codes poisoning.
    if is_factor(heap, interner, operands[0]) && is_factor(heap, interner, operands[1]) {
        let codes_of = |v: ValueId| -> Vec<i32> {
            match heap.object(v) {
                Some(RObject::Integer(vals)) => vals.clone(),
                _ => Vec::new(),
            }
        };
        let levels_of = |v: ValueId| -> Vec<String> {
            match get_attrib(heap, interner, v, "levels") {
                Some(id) => match heap.object(id) {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|x| interner.string_text(*x).to_string())
                        .collect(),
                    _ => Vec::new(),
                },
                None => Vec::new(),
            }
        };
        let acodes = codes_of(operands[0]);
        let bcodes = codes_of(operands[1]);
        let alevels = levels_of(operands[0]);
        let blevels = levels_of(operands[1]);
        let nb = blevels.len() as i32;
        if !acodes.is_empty() && !bcodes.is_empty() && nb > 0 {
            let n = acodes.len().max(bcodes.len());
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let a = acodes[i % acodes.len()];
                let b = bcodes[i % bcodes.len()];
                if a == r_core::object::NA_INTEGER || b == r_core::object::NA_INTEGER {
                    out.push(r_core::object::NA_INTEGER);
                } else {
                    out.push((a - 1) * nb + b);
                }
            }
            let mut level_texts = Vec::new();
            for al in &alevels {
                for bl in &blevels {
                    level_texts.push(interner.intern_string(&format!("{}:{}", al, bl)));
                }
            }
            let result = heap.alloc(RObject::Integer(out));
            let levels_vec = heap.alloc(RObject::String(level_texts));
            let result = copy_with_attrib(heap, interner, result, "levels", levels_vec)
                .map_err(RSignal::from)?;
            let class_vec = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
            return copy_with_attrib(heap, interner, result, "class", class_vec)
                .map_err(RSignal::from);
        }
    }
    let numeric = |value: ValueId| -> Result<(f64, bool), RSignal> {
        match heap.object(value) {
            Some(RObject::Integer(v) | RObject::Logical(v)) if !v.is_empty() => {
                if v[0] == r_core::object::NA_INTEGER {
                    Ok((f64::NAN, true))
                } else {
                    Ok((v[0] as f64, true))
                }
            }
            Some(RObject::Real(v)) if !v.is_empty() => Ok((v[0], false)),
            _ => Err(EvalError::TypeError("NA/NaN argument").into()),
        }
    };
    let (from, _from_type) = numeric(operands[0])?;
    let (to, _to_type) = numeric(operands[1])?;
    if from.is_nan() || to.is_nan() {
        return Err(EvalError::Condition("NA/NaN argument".to_string()).into());
    }
    seq_colon(heap, from, to)
}

// Shared by colon and seq.int. The effective endpoint is the last unit
// step within the range. INT_MIN is NA_INTEGER, so it requires doubles.
pub(super) fn seq_colon(heap: &mut Heap, from: f64, to: f64) -> EvalResult {
    let span = (to - from).abs();
    if !span.is_finite() || span >= (1u64 << 52) as f64 {
        return Err(EvalError::TypeError("result would be too long a vector").into());
    }
    let n = (span + 1.0 + f64::from(f32::EPSILON)) as usize;
    if from.fract() == 0.0
        && from > f64::from(i32::MIN)
        && from <= f64::from(i32::MAX)
        && let Some(sequence) =
            r_core::altrep::CompactSeq::new(n, from as i32, if from <= to { 1 } else { -1 })
    {
        return heap.alloc_integer_sequence(sequence).map_err(RSignal::from);
    }
    heap.check_allocation(n, size_of::<f64>())?;
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<f64>() {
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(if from <= to {
            from + i as f64
        } else {
            from - i as f64
        });
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `numeric(n)`/`integer(n)`/`logical(n)` — zero/FALSE-filled vectors of
/// the requested length, GNU's constructor defaults exactly.
pub fn vector_constructor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
    let length = match operands.first().and_then(|v| heap.object(*v)) {
        Some(RObject::Real(v)) if !v.is_empty() => v[0] as usize,
        Some(RObject::Integer(v)) if !v.is_empty() => v[0] as usize,
        _ => 0,
    };
    heap.check_allocation(
        length,
        match op {
            NUMERIC => 8,
            RAW_CTOR => 1,
            _ => 4,
        },
    )?;
    let body = match op {
        NUMERIC => RObject::Real(vec![0.0; length]),
        INTEGER_CTOR => RObject::Integer(vec![0; length]),
        RAW_CTOR => RObject::Raw(vec![0u8; length]),
        _ => RObject::Logical(vec![0; length]),
    };
    Ok(heap.alloc(body))
}

/// GNU's do_unlist contract — unlist(x, recursive, use.names) positional.
/// The closure layer owns defaults, length validation, and coercion; the
/// internal arm evaluates the three slots in order, applies asBool2's
/// scalar discipline to the controls, and enters the same core flattening
/// arrangement. unlist is an internal generic exactly as GNU's
/// .internalGenerics table arranges.
pub fn unlist_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(result) = try_method_dispatch(heap, interner, "unlist", args, caller_env)? {
        return Ok(result);
    }
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let recursive = gnu_boolean_scalar(heap, interner, operands[1]).map_err(RSignal::from)?;
    let use_names = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    unlist_primitive(heap, interner, operands[0], recursive, use_names)
}

/// GNU's do_islistfactor exactly — islistfactor(x, recursive) positional,
/// internal-only. recursive=FALSE demands every top-level element be a
/// factor; recursive=TRUE walks list and expression trees, treating empty
/// branches as neutral exactly as apply.c's NA lattice arranges, so a tree
/// answers true only when every leaf is a factor and at least one factor
/// leaf exists.
pub fn islistfactor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    fn tree(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
        match heap.object(value) {
            Some(RObject::List(items)) | Some(RObject::Expression(items)) => {
                let mut answer = r_core::object::NA_INTEGER;
                for item in items {
                    let leaf = tree(heap, interner, *item);
                    if leaf == 0 {
                        return 0;
                    }
                    if leaf == 1 {
                        answer = 1;
                    }
                }
                answer
            }
            _ => i32::from(is_factor(heap, interner, value)),
        }
    }
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    let recursive = gnu_boolean_scalar(heap, interner, operands[1]).map_err(RSignal::from)?;
    let is_list = matches!(
        heap.object(x),
        Some(RObject::List(_)) | Some(RObject::Expression(_))
    );
    if vector_length(heap, x).unwrap_or(0) == 0 || !is_list {
        return Ok(heap.alloc(RObject::Logical(vec![0])));
    }
    let answer = if recursive {
        tree(heap, interner, x) == 1
    } else {
        match heap.object(x) {
            Some(RObject::List(items)) | Some(RObject::Expression(items)) => {
                items.iter().all(|item| is_factor(heap, interner, *item))
            }
            _ => false,
        }
    };
    Ok(heap.alloc(RObject::Logical(vec![answer as i32])))
}

/// Flatten a list to the common atomic type. With recursion disabled,
/// preserve nested lists below the first level.
pub fn unlist_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    recursive: bool,
    use_names: bool,
) -> EvalResult {
    // GNU unlist: recursive=TRUE flattens nested lists fully and atomizes
    // to the highest type in the lattice; recursive=FALSE descends exactly
    // one list level and yields a list whose nested lists stay intact.
    // Names concatenate outer.inner with dots, positional indices gluing
    // bare exactly as GNU's name construction.
    let Some(list) = heap.get(value) else {
        return Ok(value);
    };
    if !matches!(list.body, RObject::List(_) | RObject::Pairlist { .. }) {
        return Ok(value);
    }
    // Flat homogeneous scalar lists need neither the coercion lattice nor
    // the name walk. Preserve NA/NaN payloads by copying the stored scalars.
    if let RObject::List(items) = &list.body
        && (!use_names || list.attrib == ValueId::NIL)
        && let Some(first) = items.first().and_then(|item| heap.object(*item))
    {
        fn collect_scalars<T>(
            heap: &Heap,
            items: &[ValueId],
            use_names: bool,
            scalar: impl Fn(&RObject) -> Option<T>,
        ) -> Option<Vec<T>> {
            let mut values = Vec::with_capacity(items.len());
            for &item in items {
                let slot = heap.get(item)?;
                if use_names && slot.attrib != ValueId::NIL {
                    return None;
                }
                values.push(scalar(&slot.body)?);
            }
            Some(values)
        }
        let flat = match first {
            RObject::Integer(_) => collect_scalars(heap, items, use_names, |object| match object {
                RObject::Integer(values) if values.len() == 1 => values.first().copied(),
                _ => None,
            })
            .map(RObject::Integer),
            RObject::Real(_) => collect_scalars(heap, items, use_names, |object| match object {
                RObject::Real(values) if values.len() == 1 => values.first().copied(),
                _ => None,
            })
            .map(RObject::Real),
            _ => None,
        };
        if let Some(flat) = flat {
            return Ok(heap.alloc(flat));
        }
    }
    struct Scalar {
        rank: u8,
        int: i32,
        real: f64,
        imag: f64,
        // Character leaves ride their original CHARSXP handle exactly as
        // GNU's StringAnswer arranges — unknown-marked invalid native bytes
        // and per-element encoding marks survive unlist unchanged.
        text: Option<r_core::intern::InternedStr>,
        name: String,
    }
    enum Leaf {
        Scalar(Scalar),
        Intact { value: ValueId, name: String },
    }
    fn rank_of(object: Option<&RObject>) -> u8 {
        match object {
            Some(RObject::Raw(_)) => 0,
            Some(RObject::Logical(_)) => 1,
            Some(RObject::Integer(_)) => 2,
            Some(RObject::Real(_)) => 3,
            Some(RObject::Complex(_)) => 4,
            Some(RObject::String(_)) => 5,
            _ => 0,
        }
    }
    struct Flatten<'a> {
        heap: &'a Heap,
        interner: &'a SymbolInterner,
        recursive: bool,
        use_names: bool,
        out: Vec<Leaf>,
        crossed_list: bool,
        empty_lattice: Option<u8>,
    }

    impl Flatten<'_> {
        // Return the number of leaves without an intervening tag, capped
        // at two. NewExtractNames uses it to decide whether to add suffixes.
        fn walk(&mut self, value: ValueId, prefix: &str, depth: usize) -> Result<usize, RSignal> {
            if depth > 128 {
                return Err(EvalError::Condition(
                    "evaluation nested too deeply: infinite recursion / options(expressions=)?"
                        .into(),
                )
                .into());
            }
            let heap = self.heap;
            let interner = self.interner;
            let recursive = self.recursive;
            let use_names = self.use_names;
            self.crossed_list |= depth > 0;
            let mut chain = Vec::new();
            let mut names = Vec::new();
            let items = if let Some(RObject::List(items)) = heap.object(value) {
                if use_names {
                    names = r_core::attrib::attrib_names(heap, interner, value);
                }
                items
            } else {
                let mut cursor = value;
                while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                    if chain.len() >= heap.live_count() {
                        return Err(EvalError::TypeError("invalid pairlist").into());
                    }
                    chain.push(car);
                    if use_names {
                        names.push(match heap.object(tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_owned()
                            }
                            _ => String::new(),
                        });
                    }
                    cursor = cdr;
                }
                &chain
            };
            let mut count = 0;
            for (i, item) in items.iter().enumerate() {
                let outer = names.get(i).map(String::as_str).unwrap_or("");
                let item_prefix = if prefix.is_empty() {
                    outer.to_owned()
                } else if outer.is_empty() {
                    prefix.to_string()
                } else {
                    format!("{prefix}.{outer}")
                };
                if !recursive && depth > 0 {
                    count = (count + 1).min(2);
                    self.out.push(Leaf::Intact {
                        value: *item,
                        name: item_prefix,
                    });
                    continue;
                }
                if matches!(
                    heap.object(*item),
                    Some(RObject::List(_) | RObject::Pairlist { .. })
                ) {
                    let start = self.out.len();
                    let unnamed = self.walk(*item, &item_prefix, depth + 1)?;
                    if outer.is_empty() {
                        count = (count + unnamed).min(2);
                    } else if unnamed > 1 {
                        // Named descendants use their own suffix sequence
                        // but still advance this branch's output position.
                        for (k, leaf) in self.out[start..].iter_mut().enumerate() {
                            let name = match leaf {
                                Leaf::Intact { name, .. } | Leaf::Scalar(Scalar { name, .. }) => {
                                    name
                                }
                            };
                            if *name == item_prefix {
                                name.push_str(&(k + 1).to_string());
                            }
                        }
                    }
                    continue;
                }
                if matches!(heap.object(*item), Some(RObject::Language { .. }))
                    || vector_length(heap, *item).is_none()
                {
                    // Non-vector leaves (closures, environments, symbols and
                    // similar objects) are not atomized at all: GNU carries
                    // the object intact, which also makes the whole unlist
                    // answer a list even when recursion is enabled.
                    if *item != ValueId::NIL
                        && !matches!(heap.object(*item), Some(RObject::Nil) | None)
                    {
                        if outer.is_empty() {
                            count = (count + 1).min(2);
                        }
                        self.out.push(Leaf::Intact {
                            value: *item,
                            name: item_prefix,
                        });
                    }
                    continue;
                }
                let operand = read_operand(heap, *item)?;
                let len = vector_length(heap, *item).unwrap_or(0);
                if len == 0 {
                    // GNU's coercion lattice reads zero-length atomic leaves
                    // for the answer type even though they contribute no
                    // values — NULL alone stays neutral exactly as the
                    // empty-answer lattice arranges.
                    if !matches!(operand.as_deref(), Some(RObject::Nil) | None)
                        && *item != ValueId::NIL
                        && matches!(
                            operand.as_deref(),
                            Some(RObject::Raw(_))
                                | Some(RObject::Logical(_))
                                | Some(RObject::Integer(_))
                                | Some(RObject::Real(_))
                                | Some(RObject::Complex(_))
                                | Some(RObject::String(_))
                        )
                    {
                        let rank = rank_of(operand.as_deref());
                        self.empty_lattice =
                            Some(self.empty_lattice.map_or(rank, |best| best.max(rank)));
                    }
                    continue;
                }
                if outer.is_empty() {
                    count = (count + len.min(2)).min(2);
                }
                let inner_names = if use_names {
                    r_core::attrib::attrib_names(heap, interner, *item)
                } else {
                    Vec::new()
                };
                let rank = rank_of(operand.as_deref());
                for k in 0..len {
                    let inner = inner_names.get(k).map(String::as_str).unwrap_or("");
                    let name = if outer.is_empty() || len == 1 || !inner.is_empty() {
                        if inner.is_empty() {
                            item_prefix.clone()
                        } else if item_prefix.is_empty() {
                            inner.to_owned()
                        } else {
                            format!("{item_prefix}.{inner}")
                        }
                    } else if item_prefix.is_empty() {
                        String::new()
                    } else {
                        format!("{item_prefix}{}", k + 1)
                    };
                    let (int, real, im, text) = match operand.as_deref() {
                        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                            let v = vals.get(k).copied().unwrap_or(r_core::object::NA_INTEGER);
                            let r = if v == r_core::object::NA_INTEGER {
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            } else {
                                v as f64
                            };
                            (v, r, 0.0, None)
                        }
                        Some(RObject::Real(vals)) => {
                            let v = vals.get(k).copied().unwrap_or(f64::NAN);
                            (0, v, 0.0, None)
                        }
                        Some(RObject::String(vals)) => {
                            let s = vals.get(k).copied();
                            (0, f64::NAN, 0.0, s)
                        }
                        Some(RObject::Complex(vals)) => {
                            let z = vals.get(k).copied().unwrap_or_default();
                            (0, z.r, z.i, None)
                        }
                        Some(RObject::Raw(vals)) => {
                            let v = vals.get(k).copied().unwrap_or(0);
                            (v as i32, v as f64, 0.0, None)
                        }
                        _ => (0, f64::NAN, 0.0, None),
                    };
                    self.out.push(Leaf::Scalar(Scalar {
                        rank,
                        int,
                        real,
                        imag: im,
                        text,
                        name,
                    }));
                }
            }
            Ok(count)
        }
    }
    let mut flatten = Flatten {
        heap,
        interner,
        recursive,
        use_names,
        out: Vec::new(),
        crossed_list: false,
        empty_lattice: None,
    };
    flatten.walk(value, "", 0)?;
    let Flatten {
        out: leaves,
        crossed_list,
        empty_lattice,
        ..
    } = flatten;
    // recursive=FALSE atomizes exactly like recursive=TRUE when no sublist
    // boundary was crossed — the shallow shape only appears once list
    // structure actually participates, exactly as GNU.
    if leaves
        .iter()
        .any(|leaf| matches!(leaf, Leaf::Intact { .. }))
        || (!recursive && crossed_list)
    {
        let mut items = Vec::new();
        let mut names = Vec::new();
        for leaf in &leaves {
            match leaf {
                Leaf::Scalar(Scalar {
                    rank,
                    int,
                    real,
                    text,
                    name,
                    imag,
                }) => {
                    let scalar = match rank {
                        3 => heap.alloc(RObject::Real(vec![*real])),
                        4 => heap.alloc(RObject::Complex(vec![r_core::object::RComplex {
                            r: *real,
                            i: *imag,
                        }])),
                        5 => heap.alloc(RObject::String(vec![
                            text.unwrap_or_else(|| interner.intern_string("")),
                        ])),
                        0 => heap.alloc(RObject::Raw(vec![*int as u8])),
                        1 | 2 => {
                            if *rank == 2 {
                                heap.alloc(RObject::Integer(vec![*int]))
                            } else {
                                heap.alloc(RObject::Logical(vec![*int]))
                            }
                        }
                        _ => heap.alloc(RObject::Real(vec![*real])),
                    };
                    items.push(scalar);
                    names.push(name.clone());
                }
                Leaf::Intact { value, name } => {
                    items.push(*value);
                    names.push(name.clone());
                }
            }
        }
        let result = heap.alloc(RObject::List(items));
        if use_names && names.iter().any(|n| !n.is_empty()) {
            let interned: Vec<r_core::intern::InternedStr> =
                names.iter().map(|s| interner.intern_string(s)).collect();
            let names_vec = heap.alloc(RObject::String(interned));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    let scalars = leaves.iter().filter_map(|leaf| match leaf {
        Leaf::Scalar(scalar) => Some(scalar),
        Leaf::Intact { .. } => None,
    });
    let leaf_top = scalars.clone().map(|scalar| scalar.rank).max();
    // GNU's answer type reads every leaf including zero-length atomics;
    // only their values drop out. A walk finding neither values nor typed
    // empty leaves answers NULL exactly as the empty lattice arranges.
    if leaf_top.is_none() && empty_lattice.is_none() {
        return Ok(ValueId::NIL);
    }
    let top_rank = leaf_top.unwrap_or(0).max(empty_lattice.unwrap_or(0));
    let result = match top_rank {
        5 => {
            // Numeric leaves need text only when a character leaf promotes the result.
            let values = scalars
                .clone()
                .map(|scalar| {
                    if scalar.rank == 5 {
                        return scalar.text.unwrap_or_else(|| interner.intern_string(""));
                    }
                    let text = match scalar.rank {
                        _ if r_core::object::is_na_real(scalar.real)
                            || r_core::object::is_na_real(scalar.imag) =>
                        {
                            "\0NA".into()
                        }
                        0 => format!("{:02x}", scalar.int),
                        1 => if scalar.int == 0 { "FALSE" } else { "TRUE" }.into(),
                        2 => scalar.int.to_string(),
                        3 => r_core::print::format_real_scalar_d(scalar.real, 15),
                        4 => r_core::print::format_complex_scalar_d(
                            r_core::object::RComplex {
                                r: scalar.real,
                                i: scalar.imag,
                            },
                            15,
                        ),
                        _ => String::new(),
                    };
                    interner.intern_string(&text)
                })
                .collect();
            heap.alloc(RObject::String(values))
        }
        4 => heap.alloc(RObject::Complex(
            scalars
                .clone()
                .map(|scalar| r_core::object::RComplex {
                    r: scalar.real,
                    i: scalar.imag,
                })
                .collect(),
        )),
        3 => heap.alloc(RObject::Real(
            scalars.clone().map(|scalar| scalar.real).collect(),
        )),
        // GNU's lattice exactly — raw leaves answering raw only when no
        // higher leaf participates, pure-logical unlists staying logical
        // exactly as the coercion hierarchy arranges.
        0 => heap.alloc(RObject::Raw(
            scalars.clone().map(|scalar| scalar.int as u8).collect(),
        )),
        1 => heap.alloc(RObject::Logical(
            scalars.clone().map(|scalar| scalar.int).collect(),
        )),
        _ => heap.alloc(RObject::Integer(
            scalars.clone().map(|scalar| scalar.int).collect(),
        )),
    };
    let names = scalars.map(|scalar| scalar.name.as_str());
    if use_names && names.clone().any(|n| !n.is_empty()) {
        let interned = names.map(|name| interner.intern_string(name)).collect();
        let names_vec = heap.alloc(RObject::String(interned));
        copy_with_attrib(heap, interner, result, "names", names_vec).map_err(RSignal::from)
    } else {
        Ok(result)
    }
}

/// Convert a POSIXlt broken-down object to the POSIXct scalar/vector shape
/// seq.POSIXt works on before delegating calendar stepping. The conversion
/// uses the object's governing tzone exactly as as.POSIXct.POSIXlt arranges;
/// seq itself drops element names because the result is freshly generated.
fn posixlt_as_posixct_for_seq(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(epochs) = posixlt_to_epochs(heap, interner, value)? else {
        return Ok(None);
    };
    let converted = heap.alloc(RObject::Real(epochs));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let classed =
        copy_with_attrib(heap, interner, converted, "class", class).map_err(RSignal::from)?;
    let zone = get_attrib(heap, interner, value, "tzone")
        .map(|tz| string_vec(heap, interner, tz))
        .and_then(|zones| zones.into_iter().find(|zone| !zone.is_empty()))
        .unwrap_or_else(|| "UTC".to_string());
    let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&zone)]));
    copy_with_attrib(heap, interner, classed, "tzone", tzone)
        .map(Some)
        .map_err(RSignal::from)
}

/// Whether a bare symbol actual forwards a missing no-default formal
/// through a promise chain. GNU's seq is an ordinary closure generic, so
/// seqDtime's syntactically present `end` actual still reaches seq.POSIXt
/// as missing when seqDtime itself was called without `end`; forcing-chain
/// inspection recognizes exactly that shape without evaluating anything.
/// Symbols protected by a default promise answer false — the default is a
/// real value exactly as GNU's missingness lattice arranges.
fn bare_actual_forwards_missing(
    heap: &Heap,
    _interner: &SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> bool {
    let Some(RObject::Symbol { name, .. }) = heap.object(expr) else {
        return false;
    };
    let mut frame = caller_env;
    let mut name = *name;
    let mut visited = std::collections::HashSet::new();
    while visited.insert((frame, name)) {
        let Some(binding) = r_core::env::lookup_in_frame(heap, frame, name) else {
            return false;
        };
        if binding.value == ValueId::MISSING {
            return true;
        }
        let Some(RObject::Promise { expr, env, value }) = heap.object(binding.value) else {
            return false;
        };
        if *value != ValueId::UNBOUND {
            return false;
        }
        let Some(RObject::Symbol { name: next, .. }) = heap.object(*expr) else {
            return false;
        };
        frame = *env;
        name = *next;
    }
    false
}

/// `seq(from, to, by)` — GNU's general sequence. Integer-valued from/to/by
/// yield integer sequences when from and by are both whole, matching the
/// colon operator's integer fidelity; otherwise real. Positional and named
/// argument shapes both resolve — named extraction uses the same eval_args
/// machinery since seq's operands are positional in practice.
pub fn seq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Collect raw operands with tags so seq(from=1, to=5, by=2) resolves.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cleaned_cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut pos_index: usize = 0;
    const SEQ_FORMALS: [&str; 5] = ["from", "to", "by", "length.out", "along.with"];
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let is_untagged = !matches!(heap.object(tag), Some(RObject::Symbol { .. }));
        // GNU's seq is a closure generic, so a missing formal forwarded
        // into it remains a missing actual rather than forcing an error.
        // seqDtime relies on exactly that hole: its length-only extension
        // calls seq(beg, end, ...) with end absent. The primitive lattice
        // evaluates arguments eagerly, so translate that missing-formal
        // failure back into the absent actual it represents.
        if bare_actual_forwards_missing(heap, interner, car, caller_env) {
            if is_untagged {
                pos_index += 1;
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
            continue;
        }
        let evaluated = match eval(heap, interner, car, caller_env) {
            Err(RSignal::Error(EvalError::MissingArgument(_))) => {
                if is_untagged {
                    pos_index += 1;
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
                continue;
            }
            other => other?,
        };
        let value = force_if_promise(heap, interner, evaluated)?;
        let cell_tag = if is_untagged {
            let t = SEQ_FORMALS.get(pos_index).map(|formal| {
                let sym = interner.intern_symbol(formal);
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            });
            pos_index += 1;
            t.unwrap_or(ValueId::NIL)
        } else {
            tag
        };
        cleaned_cells.push((car, cell_tag));
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's argument matching exactly as the closure lattice arranges:
    // exact tags win first, then a tag that prefixes exactly one formal
    // matches partially — seq(-pi, pi, len = 8) reaches length.out
    // exactly as GNU — while ambiguous prefixes match nothing.
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(hit) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(hit);
        }
        let partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| name.starts_with(n.as_str()) && n.len() < name.len())
            .map(|(_, v)| *v)
            .collect();
        if partials.len() == 1 {
            return Some(partials[0]);
        }
        positional.get(position).copied()
    };
    // Explicit NULL length.out is still a supplied argument in GNU's
    // closure lattice, but the sequence methods test is.null(length.out)
    // and therefore take the endpoint-stepping branch exactly as if no
    // count constrained the sequence. prettyDate relies on that shape:
    // seqDtime always passes length.out = NULL positionally when the end
    // bound governs the sequence.
    let length_out_value = lookup("length.out", 3).filter(|value| {
        *value != ValueId::NIL && !matches!(heap.object(*value), Some(RObject::Nil))
    });
    // GNU's seq S3 dispatch for Date and POSIXt endpoints (including calls
    // with `from` omitted, such as `seq(to = to, by = ..., length.out = ...)`):
    // delegate directly to `seq.Date` / `seq.POSIXt` so optional `from`,
    // default `by`, integer preservation, and arity validation match GNU.
    let dispatch_probe = lookup("from", 0).or_else(|| lookup("to", 1));
    if let Some(probe) = dispatch_probe
        && (is_date_classed(heap, interner, probe)
            || is_posixct_classed(heap, interner, probe)
            || is_posixlt_classed(heap, interner, probe))
    {
        let mut clean_args = ValueId::NIL;
        for (car, tag) in cleaned_cells.iter().rev() {
            clean_args = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: clean_args,
                tag: *tag,
            });
        }
        // Preserve argument tags even on cell 0 (e.g. `seq(to = to,
        // length.out = 4L)` where `from` is omitted and `to` is cell 0):
        // invoke `seq.<class>` directly as a language call so `to = ...`
        // binds to formal `to` rather than positional `from`.
        if let Some(class_attr) = get_attrib(heap, interner, probe, "class") {
            for cls in string_vec(heap, interner, class_attr) {
                let method_name = format!("seq.{cls}");
                let method_sym = interner.intern_symbol(&method_name);
                if let Some((method, lexical)) =
                    dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
                {
                    let head = if lexical {
                        heap.alloc(RObject::Symbol {
                            name: method_sym,
                            value: ValueId::NIL,
                            internal: ValueId::NIL,
                        })
                    } else {
                        method
                    };
                    let call = heap.alloc(RObject::Language {
                        car: head,
                        cdr: clean_args,
                        tag: ValueId::NIL,
                    });
                    return eval(heap, interner, call, caller_env);
                }
            }
        }
    }
    let value_len = |heap: &Heap, id: ValueId| -> usize {
        if id == ValueId::NIL || id == ValueId::EMPTY_ENV {
            return 0;
        }
        match heap.object(id) {
            Some(RObject::Nil) => 0,
            Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => v.len(),
            Some(RObject::Real(v)) => v.len(),
            Some(RObject::Complex(v)) => v.len(),
            Some(RObject::String(v)) => v.len(),
            Some(RObject::Raw(v)) => v.len(),
            Some(RObject::List(v)) | Some(RObject::Expression(v)) => v.len(),
            Some(RObject::Pairlist { .. }) => {
                let mut n = 0;
                let mut cur = id;
                while let Some((_, next, _)) = pairlist_parts(heap, cur) {
                    n += 1;
                    if next == ValueId::NIL {
                        break;
                    }
                    cur = next;
                }
                n
            }
            None => 0,
            _ => 1,
        }
    };
    let from_opt = lookup("from", 0);
    if let Some(from) = from_opt {
        // GNU's seq.Date dispatch for numeric steps exactly as seq.Date
        // arranges: epoch days step directly, length.out supplies the count
        // when `to` is absent, and the result reclasses to Date without ever
        // passing through the one-argument seq.default along lattice.
        if is_date_classed(heap, interner, from) {
            let by_numeric = match lookup("by", 2) {
                Some(by) if !matches!(heap.object(by), Some(RObject::String(_))) => {
                    Some(first_real(heap, by).map_err(RSignal::from)?)
                }
                None => Some(1.0),
                _ => None,
            };
            if let Some(step) = by_numeric {
                let start = first_real(heap, from).map_err(RSignal::from)?;
                let values: Vec<f64> = if let Some(endpoint) = lookup("to", 1) {
                    let end = first_real(heap, endpoint).map_err(RSignal::from)?;
                    if step == 0.0 {
                        return Err(EvalError::TypeError("seq by zero").into());
                    }
                    let mut out = Vec::new();
                    let mut current = start;
                    for _ in 0..100_000_000 {
                        if (step > 0.0 && current > end) || (step < 0.0 && current < end) {
                            break;
                        }
                        out.push(current);
                        current += step;
                    }
                    out
                } else if let Some(length_value) = length_out_value {
                    let n = first_real(heap, length_value).map_err(RSignal::from)?;
                    if n < 0.0 {
                        return Err(
                            EvalError::Condition("invalid 'length.out' value".to_string()).into(),
                        );
                    }
                    let n = n as usize;
                    (0..n).map(|i| start + i as f64 * step).collect()
                } else {
                    vec![start]
                };
                let out = heap.alloc(RObject::Real(values));
                let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
                return copy_with_attrib(heap, interner, out, "class", class)
                    .map_err(RSignal::from);
            }
        }
        // GNU's seq.Date/seq.POSIXt dispatch: a character `by` on classed
        // input selects calendar units — day/week fixed, month/quarter/year
        // civil — and `to` may be absent when length.out is given.
        if let Some(by_val) = lookup("by", 2) {
            let spec = match heap.object(by_val) {
                Some(RObject::String(values)) if !values.is_empty() => {
                    Some(interner.string_text(values[0]).to_string())
                }
                _ => None,
            };
            if let Some(spec) = spec {
                // seq.POSIXt begins with as.POSIXct on both endpoints. The
                // classed-list POSIXlt shape cannot participate in numeric
                // stepping directly, so convert it before entering the shared
                // fixed/civil calendar lattice.
                let seq_from = if is_posixlt_classed(heap, interner, from) {
                    posixlt_as_posixct_for_seq(heap, interner, from)?.unwrap_or(from)
                } else {
                    from
                };
                let seq_to = match lookup("to", 1) {
                    Some(endpoint) if is_posixlt_classed(heap, interner, endpoint) => {
                        posixlt_as_posixct_for_seq(heap, interner, endpoint)?.or(Some(endpoint))
                    }
                    other => other,
                };
                if is_date_classed(heap, interner, seq_from)
                    || is_posixct_classed(heap, interner, seq_from)
                {
                    return seq_datetime(heap, interner, seq_from, seq_to, &spec, length_out_value);
                }
            }
        }
    }
    let to_opt = lookup("to", 1);
    let by_opt = lookup("by", 2);
    let along_with = lookup("along.with", 4);
    if let Some(by_val) = by_opt
        && value_len(heap, by_val) != 1
    {
        return Err(EvalError::Condition("'by' must be of length 1".to_string()).into());
    }
    let (length_out, length_out_is_int) = match length_out_value {
        Some(lo) => {
            if value_len(heap, lo) != 1 {
                return Err(
                    EvalError::Condition("'length.out' must be of length 1".to_string()).into(),
                );
            }
            let n = first_real(heap, lo).map_err(RSignal::from)?;
            if !n.is_finite() || n < 0.0 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            let is_int = matches!(heap.object(lo), Some(RObject::Integer(_)));
            (Some(n.ceil() as usize), is_int)
        }
        None => match along_with {
            Some(aw) => (Some(value_len(heap, aw)), true),
            None => (None, false),
        },
    };
    let in_i32 = |v: f64| v.fract() == 0.0 && v >= (i32::MIN + 1) as f64 && v <= i32::MAX as f64;
    if from_opt.is_none() && to_opt.is_none() {
        return match length_out {
            Some(0) => Ok(heap.alloc(RObject::Integer(Vec::new()))),
            Some(n) => {
                let out: Vec<i32> = (1..=n as i32).collect();
                Ok(heap.alloc(RObject::Integer(out)))
            }
            None => Ok(heap.alloc(RObject::Integer(vec![1]))),
        };
    }
    if let Some(from) = from_opt
        && to_opt.is_none()
    {
        let len = value_len(heap, from);
        if by_opt.is_none() && length_out.is_none() {
            // GNU's seq.default single-argument lattice: a numeric scalar
            // must be finite and answers 1L:from (so seq(0) is c(1L, 0L)
            // and seq(-2) counts down); anything else answers seq_len of
            // its length.
            let numeric_scalar = len == 1
                && matches!(
                    heap.object(from),
                    Some(RObject::Integer(_) | RObject::Real(_))
                )
                && get_attrib(heap, interner, from, "class").is_none();
            if numeric_scalar {
                let to = first_real(heap, from).map_err(RSignal::from)?;
                let is_na_int = matches!(heap.object(from), Some(RObject::Integer(v)) if v[0] == r_core::object::NA_INTEGER);
                if !to.is_finite() || is_na_int {
                    return Err(
                        EvalError::Condition("'from' must be a finite number".to_string()).into(),
                    );
                }
                let count = ((to - 1.0).abs() + 1.0 + f32::EPSILON as f64).floor() as i64;
                if to.abs() > i32::MAX as f64 {
                    let out: Vec<f64> = (0..count)
                        .map(|k| {
                            if to >= 1.0 {
                                1.0 + k as f64
                            } else {
                                1.0 - k as f64
                            }
                        })
                        .collect();
                    return Ok(heap.alloc(RObject::Real(out)));
                }
                let last = if to >= 1.0 {
                    count as i32
                } else {
                    2 - count as i32
                };
                let sequence = r_core::altrep::CompactSeq::int_range(1, last)
                    .expect("seq endpoints are finite integers in range");
                return heap.alloc_integer_sequence(sequence).map_err(RSignal::from);
            }
            let n = len as i32;
            if n < 1 {
                return Ok(heap.alloc(RObject::Integer(Vec::new())));
            }
            let out: Vec<i32> = (1..=n).collect();
            return Ok(heap.alloc(RObject::Integer(out)));
        }
        if len != 1 {
            return Err(EvalError::Condition("'from' must be of length 1".to_string()).into());
        }
        let from_v = first_real(heap, from).map_err(RSignal::from)?;
        if let Some(n) = length_out {
            if n == 0 {
                return Ok(heap.alloc(RObject::Integer(Vec::new())));
            }
            let by_v = match by_opt {
                Some(b) => first_real(heap, b).map_err(RSignal::from)?,
                None => 1.0,
            };
            let out: Vec<f64> = (0..n).map(|i| from_v + i as f64 * by_v).collect();
            let from_is_int = matches!(heap.object(from), Some(RObject::Integer(_)));
            let by_is_int = by_opt
                .map(|b| matches!(heap.object(b), Some(RObject::Integer(_))))
                .unwrap_or(true);
            if from_is_int && by_is_int && out.iter().all(|v| in_i32(*v)) {
                let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
                return Ok(heap.alloc(RObject::Integer(ints)));
            }
            return Ok(heap.alloc(RObject::Real(out)));
        }
    }
    if from_opt.is_none()
        && let Some(to) = to_opt
        && let Some(n) = length_out
    {
        if n == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        let to_v = first_real(heap, to).map_err(RSignal::from)?;
        let by_v = match by_opt {
            Some(b) => first_real(heap, b).map_err(RSignal::from)?,
            None => 1.0,
        };
        let from_v = to_v - (n - 1) as f64 * by_v;
        let mut out: Vec<f64> = (0..n).map(|i| from_v + i as f64 * by_v).collect();
        if let Some(last) = out.last_mut() {
            *last = to_v;
        }
        let to_is_int = matches!(heap.object(to), Some(RObject::Integer(_)));
        let by_is_int = by_opt
            .map(|b| matches!(heap.object(b), Some(RObject::Integer(_))))
            .unwrap_or(true);
        let _ = length_out_is_int;
        if to_is_int && by_is_int && out.iter().all(|v| in_i32(*v)) {
            let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
            return Ok(heap.alloc(RObject::Integer(ints)));
        }
        return Ok(heap.alloc(RObject::Real(out)));
    }
    // GNU seq.default handles complex endpoints when length.out / along.with
    // (or by) is supplied by interpolating real and imaginary parts linearly.
    let any_complex = [from_opt, to_opt, by_opt]
        .into_iter()
        .flatten()
        .any(|v| matches!(heap.object(v), Some(RObject::Complex(_))));
    if any_complex {
        let to_cplx = |v: ValueId| -> Result<r_core::object::RComplex, RSignal> {
            match heap.object(v) {
                Some(RObject::Complex(vals)) if !vals.is_empty() => Ok(vals[0]),
                _ => Ok(r_core::object::RComplex {
                    r: first_real(heap, v).map_err(RSignal::from)?,
                    i: 0.0,
                }),
            }
        };
        let z_from = match from_opt {
            Some(f) => to_cplx(f)?,
            None => r_core::object::RComplex { r: 1.0, i: 0.0 },
        };
        if let Some(n) = length_out {
            if n == 0 {
                return Ok(heap.alloc(RObject::Complex(Vec::new())));
            }
            if n == 1 {
                return Ok(heap.alloc(RObject::Complex(vec![z_from])));
            }
            let out = if let Some(to_val) = to_opt {
                let z_to = to_cplx(to_val)?;
                let mut v: Vec<r_core::object::RComplex> = (0..n)
                    .map(|k| {
                        let t = k as f64 / (n - 1) as f64;
                        r_core::object::RComplex {
                            r: z_from.r + t * (z_to.r - z_from.r),
                            i: z_from.i + t * (z_to.i - z_from.i),
                        }
                    })
                    .collect();
                if let Some(last) = v.last_mut() {
                    *last = z_to;
                }
                v
            } else {
                let z_by = match by_opt {
                    Some(b) => to_cplx(b)?,
                    None => r_core::object::RComplex { r: 1.0, i: 0.0 },
                };
                (0..n)
                    .map(|k| r_core::object::RComplex {
                        r: z_from.r + k as f64 * z_by.r,
                        i: z_from.i + k as f64 * z_by.i,
                    })
                    .collect()
            };
            return Ok(heap.alloc(RObject::Complex(out)));
        }
    }
    let from_v = match from_opt {
        Some(from) => first_real(heap, from).map_err(RSignal::from)?,
        None => 1.0,
    };
    let to_v = match to_opt {
        Some(to) => first_real(heap, to).map_err(RSignal::from)?,
        None => 1.0,
    };
    let by_v = match lookup("by", 2) {
        Some(by) => first_real(heap, by).map_err(RSignal::from)?,
        None => match length_out {
            // GNU exactly: length.out interpolates the inclusive endpoints,
            // the step derived so the final point lands on `to`.
            Some(n) if n > 1 => (to_v - from_v) / (n - 1) as f64,
            Some(_) => 1.0,
            None => {
                if to_v < from_v {
                    -1.0
                } else {
                    1.0
                }
            }
        },
    };
    let interpolation = length_out.is_some() && lookup("by", 2).is_none();
    if by_v == 0.0 && !interpolation && to_v != from_v {
        return Err(EvalError::Condition("invalid '(to - from)/by'".to_string()).into());
    }
    let mut out: Vec<f64> = Vec::new();
    if let Some(n) = length_out.filter(|_| lookup("by", 2).is_none()) {
        heap.check_allocation(n, size_of::<f64>())?;
        if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<f64>() {
            return Err(EvalError::TypeError("allocation is too large").into());
        }
        out.reserve_exact(n);
        // GNU seq.default keeps both endpoints verbatim. When the span
        // overflows, divide the endpoints before taking their difference.
        if n > 0 {
            out.push(from_v);
        }
        if n > 2 {
            if by_v.is_finite() {
                out.extend((1..n - 1).map(|i| from_v + i as f64 * by_v));
            } else {
                let first = from_v / 4.0;
                let step = (to_v / 4.0 - first) / (n - 1) as f64;
                out.extend((1..n - 1).map(|i| (first + i as f64 * step) * 4.0));
            }
        }
        if n > 1 {
            out.push(to_v);
        }
    } else {
        // GNU seq.default's by-stepping arrangement: the number of steps is
        // derived once from the endpoint distance, then every point is
        // computed by multiplication rather than cumulative addition. This
        // avoids the drift that made seq(0, 1, by=.1)[11] differ from 1.
        let del = to_v - from_v;
        let finite_del = del.is_finite();
        let n = if by_v == 0.0 && del == 0.0 {
            0.0
        } else if finite_del {
            del / by_v
        } else {
            to_v / by_v - from_v / by_v
        };
        if !n.is_finite() {
            return Err(EvalError::Condition("invalid '(to - from)/by'".to_string()).into());
        }
        if n < 0.0 {
            return Err(EvalError::Condition("wrong sign in 'by' argument".to_string()).into());
        }
        if n > i32::MAX as f64 {
            return Err(EvalError::Condition("'by' argument is much too small".to_string()).into());
        }
        if finite_del && del.abs() / to_v.abs().max(from_v.abs()) < 100.0 * f64::EPSILON {
            out.push(from_v);
        } else {
            let steps = (n + 1e-10).floor() as usize;
            for i in 0..=steps {
                let scaled = i as f64;
                let x = if finite_del {
                    from_v + scaled * by_v
                } else {
                    (from_v / 4.0 + scaled * (by_v / 4.0)) * 4.0
                };
                out.push(if by_v > 0.0 { x.min(to_v) } else { x.max(to_v) });
            }
        }
    }
    // GNU fidelity: integer-valued from and by produce integer sequences.
    let whole = from_v.fract() == 0.0 && by_v.fract() == 0.0 && out.iter().all(|v| in_i32(*v));
    if whole {
        let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
        return Ok(heap.alloc(RObject::Integer(ints)));
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `rep(x, times)` — GNU's simplest repetition shape: the whole vector
/// repeats times over. Per-element repetition (times as a vector) is
/// future work.
pub fn rep_primitive(heap: &mut Heap, source: ValueId, times: ValueId) -> EvalResult {
    let n = first_real(heap, times).map_err(RSignal::from)? as usize;
    macro_rules! repeat {
        ($variant:ident) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    let mut out = Vec::with_capacity(values.len() * n);
                    for _ in 0..n {
                        out.extend(values.iter().copied());
                    }
                    return Ok(heap.alloc(RObject::$variant(out)));
                }
                _ => {}
            }
        };
    }
    repeat!(Logical);
    repeat!(Integer);
    repeat!(Real);
    repeat!(String);
    repeat!(Raw);
    repeat!(Complex);
    match heap.object(source) {
        Some(RObject::List(values)) => {
            let mut out = Vec::with_capacity(values.len() * n);
            for _ in 0..n {
                out.extend(values.iter().copied());
            }
            Ok(heap.alloc(RObject::List(out)))
        }
        _ => Err(EvalError::TypeError("rep requires a vector").into()),
    }
}

/// `rep` argument resolution: GNU's forms are rep(x, times), rep(x, each),
/// and per-element times vectors — all composable. Tagged arguments resolve
/// before positional exactly as GNU's formals ordering.
pub fn rep_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // A rep method owns the complete result. Applying the default
    // length.out or names logic to it again can flatten classed lists
    // (notably POSIXlt) and discard attributes supplied by the method.
    let probe = dispatch_or_eval_probe(heap, interner, "rep", args, caller_env)?;
    if let Some(result) = probe.dispatched {
        return Ok(result);
    }
    let roots = heap.eval.eval_roots.frame();
    let args = roots.protect(probe.promised_args);
    let result = roots.protect(rep_dispatch_inner(heap, interner, args, caller_env)?);
    // length.out truncates or recycles the repetition exactly as GNU.
    let mut length_out: Option<usize> = None;
    let mut times_hint: usize = 1;
    let mut each_hint: usize = 1;
    // GNU's per-element times vector rides the names replication exactly
    // as it rides the payload: element i's name travels with element i's
    // copies — the alist(x, , drop=FALSE) construction head.array relies
    // on keeping the `drop` tag aligned with its own element.
    let mut times_value: Option<ValueId> = None;
    let mut positional_values: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        if tag_name.as_deref().is_none_or(|t| t.is_empty()) {
            positional_values.push(v);
        }
        match tag_name.as_deref() {
            Some(tag) if !tag.is_empty() && "length.out".starts_with(tag) => {
                length_out = match heap.object(v) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        vals.first().copied().map(|x| x as usize)
                    }
                    Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as usize),
                    _ => None,
                };
            }
            Some(tag) if !tag.is_empty() && "times".starts_with(tag) => {
                times_value = Some(v);
                times_hint = match heap.object(v) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        vals.first().copied().unwrap_or(1) as usize
                    }
                    Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(1.0) as usize,
                    _ => 1,
                };
            }
            Some(tag) if !tag.is_empty() && "each".starts_with(tag) => {
                each_hint = match heap.object(v) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        vals.first().copied().unwrap_or(1) as usize
                    }
                    Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(1.0) as usize,
                    _ => 1,
                };
            }
            _ => {}
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Positional times exactly as the formals ordering arranges — the
    // second untagged argument binds times when no tagged argument did.
    if times_value.is_none() {
        times_value = positional_values.get(1).copied();
    }
    let times_schedule: Option<Vec<usize>> = times_value.and_then(|tv| match heap.object(tv) {
        Some(RObject::Integer(values)) if values.len() > 1 => {
            Some(values.iter().map(|v| (*v).max(0) as usize).collect())
        }
        Some(RObject::Real(values)) if values.len() > 1 => {
            Some(values.iter().map(|v| (*v as i32).max(0) as usize).collect())
        }
        _ => None,
    });
    if result == ValueId::NIL {
        if length_out.is_some_and(|length| length > 0) {
            super::conditions::signal_warning_with_call(
                heap,
                interner,
                "'x' is NULL so the result will be NULL",
                caller_env,
                heap.eval.primitive_call,
            )?;
        }
        return Ok(ValueId::NIL);
    }
    let result = match length_out {
        Some(target) => resize_vector(heap, interner, result, target)?,
        None => result,
    };
    // GNU's rep replicates the names attribute parallel to the payload:
    // each-element repetition contiguous, whole-vector repetition in
    // blocks, length.out recycling alongside the values.
    if let Ok(source_ops) = eval_args(heap, interner, args, caller_env, 1) {
        let source = source_ops[0];
        let source_names: Vec<String> = match get_attrib(heap, interner, source, "names") {
            Some(n) => string_vec(heap, interner, n),
            None => Vec::new(),
        };
        let has_names = match get_attrib(heap, interner, result, "names") {
            Some(n) => !string_vec(heap, interner, n).is_empty(),
            None => false,
        };
        if !source_names.is_empty() && !has_names {
            let out_len = vector_length(heap, result).unwrap_or(0);
            let src_len = source_names.len();
            let mut replicated: Vec<String> = Vec::new();
            if let Some(schedule) = &times_schedule {
                // Per-element times vector: element i's name repeats
                // schedule[i] times contiguously exactly as its payload
                // copies do, each multiplying the contiguity.
                for (i, name) in source_names.iter().enumerate() {
                    let start = i * each_hint;
                    let count: usize = if start >= schedule.len() {
                        0
                    } else {
                        schedule[start..((i + 1) * each_hint).min(schedule.len())]
                            .iter()
                            .sum()
                    };
                    for _ in 0..count {
                        replicated.push(name.clone());
                    }
                }
            } else if each_hint > 1 {
                // each: every name contiguous, the whole pattern times times.
                for _ in 0..times_hint {
                    for name in &source_names {
                        for _ in 0..each_hint {
                            replicated.push(name.clone());
                        }
                    }
                }
            } else {
                // times blocks: the names vector repeats as a unit.
                for _ in 0..times_hint {
                    replicated.extend(source_names.iter().cloned());
                }
            }
            // Recycle to the output length exactly as the values did.
            if replicated.len() != out_len && !replicated.is_empty() {
                let base = replicated.clone();
                replicated = (0..out_len).map(|i| base[i % base.len()].clone()).collect();
            }
            replicated.truncate(out_len);
            if replicated.len() == out_len && out_len > 0 {
                let names_obj = heap.alloc(RObject::String(
                    replicated
                        .iter()
                        .map(|n| interner.intern_string(n))
                        .collect(),
                ));
                let _ = &src_len;
                let stamped = copy_with_attrib(heap, interner, result, "names", names_obj)
                    .map_err(RSignal::from)?;
                return finish_rep_classed(heap, interner, args, caller_env, stamped);
            }
        }
    }
    finish_rep_classed(heap, interner, args, caller_env, result)
}

pub fn finish_rep_classed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    result: ValueId,
) -> EvalResult {
    // GNU's rep methods for datetime classes keep the chain — class and
    // tzone replicate across the repeated payload exactly.
    if let Ok(operands) = eval_args(heap, interner, args, caller_env, 1) {
        let source = operands[0];
        if is_posixct_classed(heap, interner, source) && !is_posixct_classed(heap, interner, result)
        {
            let tz = get_attrib(heap, interner, source, "tzone");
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
        if is_date_classed(heap, interner, source)
            && !is_posixct_classed(heap, interner, source)
            && !is_date_classed(heap, interner, result)
        {
            let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
            return copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from);
        }
    }
    Ok(result)
}

pub fn rep_dispatch_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let value = materialize_operand(heap, value)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's argument matching exactly as the closure lattice arranges:
    // exact tags win first, then a tag that prefixes exactly one formal
    // matches partially — seq(-pi, pi, len = 8) reaches length.out
    // exactly as GNU — while ambiguous prefixes match nothing.
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(hit) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(hit);
        }
        let partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| name.starts_with(n.as_str()) && n.len() < name.len())
            .map(|(_, v)| *v)
            .collect();
        if partials.len() == 1 {
            return Some(partials[0]);
        }
        positional.get(position).copied()
    };
    let source = match lookup("x", 0) {
        Some(v) => v,
        None => return Err(EvalError::TypeError("rep requires input").into()),
    };
    if source == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    let each = match lookup("each", 2) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)? as usize,
        None => 1,
    };
    // GNU's list arrangement exactly as do_rep arranges — a list-valued
    // times unlists to the numeric schedule before any consumption,
    // list(3) answering as 3 and list(2,1) as c(2,1).
    let times_value = lookup("times", 1).map(|tv| {
        if matches!(heap.object(tv), Some(RObject::List(_))) {
            let items: Vec<ValueId> = match heap.object(tv) {
                Some(RObject::List(items)) => items.clone(),
                _ => Vec::new(),
            };
            let mut ints: Vec<i32> = Vec::new();
            let mut atomic = true;
            for item in &items {
                match heap.object(*item) {
                    Some(RObject::Integer(v)) if v.len() == 1 => ints.push(v[0]),
                    Some(RObject::Real(v)) if v.len() == 1 => ints.push(v[0] as i32),
                    Some(RObject::Logical(v)) if v.len() == 1 => ints.push(v[0]),
                    _ => {
                        atomic = false;
                        break;
                    }
                }
            }
            if atomic {
                heap.alloc(RObject::Integer(ints))
            } else {
                tv
            }
        } else {
            tv
        }
    });
    // Per-element times vector: replicate element i exactly times[i] times.
    if let Some(tv) = times_value {
        let per_element: Option<Vec<usize>> = match heap.object(tv) {
            Some(RObject::Integer(values)) if values.len() > 1 => {
                Some(values.iter().map(|v| (*v).max(0) as usize).collect())
            }
            Some(RObject::Real(values)) if values.len() > 1 => {
                Some(values.iter().map(|v| (*v as i32).max(0) as usize).collect())
            }
            _ => None,
        };
        if let Some(schedule) = per_element {
            // GNU's do_rep validation exactly — a vector times must cover
            // the each-expanded extent precisely, erroring with the
            // each-qualified message whenever each itself is not one.
            let lx = vector_length(heap, source).unwrap_or(0);
            if schedule.len() != lx * each {
                let message = if each == 1 {
                    "invalid 'times' argument".to_string()
                } else {
                    "invalid 'times' argument, given the value of 'each'".to_string()
                };
                return Err(EvalError::Condition(message).into());
            }
            return rep_per_element(heap, source, &schedule, each);
        }
    }
    let times = match times_value {
        Some(tv) => first_real(heap, tv).map_err(RSignal::from)? as usize,
        None => 1,
    };
    if each > 1 {
        return rep_each(heap, source, times, each);
    }
    let times_scalar = heap.alloc(RObject::Real(vec![times as f64]));
    rep_primitive(heap, source, times_scalar)
}

/// Elementwise repetition: element i appears times[i] times, each repeated
/// contiguously — GNU's rep(x, times=vector) shape.
pub fn rep_per_element(
    heap: &mut Heap,
    source: ValueId,
    schedule: &[usize],
    each: usize,
) -> EvalResult {
    macro_rules! per_type {
        ($variant:ident) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    let mut out = Vec::new();
                    for (i, value) in values.iter().enumerate() {
                        // GNU's rep4 exactly — the schedule entries within
                        // each element's group of `each` sum into its copy
                        // count rather than multiplying the first entry.
                        let count: usize = schedule[i * each..((i + 1) * each).min(schedule.len())]
                            .iter()
                            .sum();
                        for _ in 0..count {
                            out.push(*value);
                        }
                    }
                    return Ok(heap.alloc(RObject::$variant(out)));
                }
                _ => {}
            }
        };
    }
    per_type!(Integer);
    per_type!(Real);
    per_type!(Complex);
    if let Some(RObject::List(values)) = heap.object(source) {
        let mut out = Vec::new();
        for (i, value) in values.iter().enumerate() {
            let count: usize = schedule[i * each..((i + 1) * each).min(schedule.len())]
                .iter()
                .sum();
            for _ in 0..count {
                out.push(*value);
            }
        }
        return Ok(heap.alloc(RObject::List(out)));
    }
    per_type!(Logical);
    per_type!(String);
    Err(EvalError::TypeError("rep requires an atomic vector").into())
}

/// `rep(x, each=k)` — every element repeats k times contiguously before
/// the next, then the whole pattern repeats times over.
pub fn rep_each(heap: &mut Heap, source: ValueId, times: usize, each: usize) -> EvalResult {
    macro_rules! per_type {
        ($variant:ident) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    let mut out = Vec::new();
                    for _ in 0..times {
                        for value in values.iter() {
                            for _ in 0..each {
                                out.push(*value);
                            }
                        }
                    }
                    return Ok(heap.alloc(RObject::$variant(out)));
                }
                _ => {}
            }
        };
    }
    per_type!(Integer);
    per_type!(Real);
    per_type!(Logical);
    per_type!(String);
    Err(EvalError::TypeError("rep requires an atomic vector").into())
}

/// lengths — per-element lengths of a list or vector, integer-typed
/// exactly as GNU.
/// GNU array.c dispatch_xlength. Avoid evaluating language objects stored
/// as list elements. Only classed values can invoke a length method.
fn dispatched_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    env: ValueId,
) -> Result<usize, RSignal> {
    if get_attrib(heap, interner, x, "class").is_none() {
        return storage_length(heap, x);
    }
    let roots = heap.eval.eval_roots.frame();
    let forced = heap.alloc(RObject::Promise {
        expr: x,
        env,
        value: x,
    });
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let v = length_primitive(heap, interner, args, env)?;
    match heap.object(v) {
        Some(RObject::Integer(n)) if !n.is_empty() && n[0] >= 0 => Ok(n[0] as usize),
        Some(RObject::Real(n))
            if !n.is_empty() && n[0].is_finite() && n[0] >= 0.0 && n[0] <= (1u64 << 52) as f64 =>
        {
            Ok(n[0] as usize)
        }
        _ => Err(EvalError::TypeError("invalid length").into()),
    }
}

fn element_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    i: usize,
    env: ValueId,
) -> Result<usize, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let element = if get_attrib(heap, interner, x, "class").is_some() {
        // GNU passes a double subscript to user-defined [[ methods.
        let index = heap.alloc(RObject::Real(vec![(i + 1) as f64]));
        let args = roots.protect(evaluation::evaluated_pairlist(
            heap,
            interner,
            &[(x, String::new()), (index, String::new())],
        ));
        extract_primitive(heap, interner, args, env)?
    } else {
        match heap.object(x) {
            Some(RObject::List(v) | RObject::Expression(v)) => *v
                .get(i)
                .ok_or(EvalError::TypeError("subscript out of bounds"))?,
            _ => return Err(EvalError::TypeError("invalid list").into()),
        }
    };
    roots.protect(element);
    dispatched_length(heap, interner, element, env)
}

pub fn lengths_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let x = operands[0];
    let use_names = coerce_logical_scalar(heap, operands[1])?
        .ok_or(EvalError::TypeError("invalid 'use.names' value"))?;
    if let Some(value) =
        try_method_dispatch_evaluated(heap, interner, "lengths", args, &operands, caller_env)?
    {
        return Ok(value);
    }
    let list = match heap.object(x) {
        Some(RObject::List(_) | RObject::Expression(_) | RObject::S4Object) => true,
        Some(
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::String(_)
            | RObject::Raw(_)
            | RObject::Altrep(_)
            | RObject::Nil,
        ) => false,
        _ if x == ValueId::NIL => false,
        _ => return Err(EvalError::TypeError("'x' must be a list or atomic vector").into()),
    };
    let mut n = dispatched_length(heap, interner, x, caller_env)?;
    heap.check_allocation(n, size_of::<i32>())?;
    let mut short = Vec::new();
    let too_large = |_| EvalError::TypeError("allocation is too large");
    short.try_reserve_exact(n).map_err(too_large)?;
    if list {
        for i in 0..n {
            let len = element_length(heap, interner, x, i, caller_env)?;
            let Ok(len) = i32::try_from(len) else { break };
            short.push(len);
        }
    } else {
        short.resize(n, 1);
    }
    let result = if short.len() == n {
        heap.alloc(RObject::Integer(short))
    } else {
        // GNU retries the entire traversal for long elements. Release the
        // narrow buffer before dispatching length and admitting its replacement.
        drop(short);
        n = dispatched_length(heap, interner, x, caller_env)?;
        heap.check_allocation(n, size_of::<f64>())?;
        let mut wide = Vec::new();
        wide.try_reserve_exact(n).map_err(too_large)?;
        for i in 0..n {
            wide.push(element_length(heap, interner, x, i, caller_env)? as f64);
        }
        heap.alloc(RObject::Real(wide))
    };
    let mut result = roots.protect(result);
    for key in ["dim", "names", "dimnames"] {
        if key != "dim" && !use_names {
            break;
        }
        if let Some(attr) = get_attrib(heap, interner, x, key) {
            if key == "names"
                && let Some(count) = vector_length(heap, attr)
                && count > n
            {
                return Err(EvalError::Condition(format!(
                    "'names' attribute [{count}] must be the same length as the vector [{n}]"
                ))
                .into());
            }
            result = roots.protect(copy_with_attrib(heap, interner, result, key, attr)?);
        }
    }
    Ok(result)
}

/// split(x, f) — group elements by the factor or vector f. Group keys are
/// the sorted unique non-NA levels; elements carry their names exactly as
/// GNU; list input splits elementwise.
pub fn split_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "f", "drop", "sep", "lex.order"],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError("split requires x"))
        .map_err(RSignal::from)?;
    let f = bound[1]
        .ok_or(EvalError::TypeError("split requires f"))
        .map_err(RSignal::from)?;
    let xlen = vector_length(heap, x).unwrap_or(0);
    let nfac = vector_length(heap, f).unwrap_or(0);
    if nfac == 0 && xlen > 0 {
        return Err(EvalError::TypeError("group length is 0 but data length > 0").into());
    }
    if nfac > 0 && !xlen.is_multiple_of(nfac) {
        signal_warning(
            heap,
            interner,
            "data length is not a multiple of split variable",
            caller_env,
        )?;
    }

    let drop = bound[2].is_some_and(|value| logical_scalar(heap, value));
    let mut positions;
    let key_names = if is_factor(heap, interner, f)
        && let Some(levels) = get_attrib(heap, interner, f, "levels")
        && let (Some(RObject::Integer(codes)), Some(RObject::String(labels))) =
            (heap.object(f), heap.object(levels))
    {
        // Factors already encode the group as a one-based level position.
        // Buckets keep both the declared order and the input row order.
        positions = vec![Vec::new(); labels.len()];
        for (index, &code) in codes.iter().cycle().take(xlen).enumerate() {
            if code == r_core::object::NA_INTEGER {
                continue;
            }
            let Some(bucket) = usize::try_from(code)
                .ok()
                .and_then(|code| code.checked_sub(1))
                .and_then(|code| positions.get_mut(code))
            else {
                return Err(EvalError::TypeError("factor has bad level").into());
            };
            bucket.push(index);
        }
        let mut index = 0;
        let names = labels
            .iter()
            .copied()
            .filter(|_| {
                let keep = !drop || !positions[index].is_empty();
                index += 1;
                keep
            })
            .collect();
        if drop {
            positions.retain(|group| !group.is_empty());
        }
        names
    } else {
        let codes = strings_of_value(heap, interner, f)?;
        let mut groups = std::collections::HashMap::<String, Vec<usize>>::new();
        for (index, &code) in codes.iter().cycle().take(xlen).enumerate() {
            let text = interner.string_text(code);
            if text != "\0NA" {
                if let Some(group) = groups.get_mut(text) {
                    group.push(index);
                } else {
                    groups.insert(text.to_owned(), vec![index]);
                }
            }
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        if matches!(heap.object(f), Some(RObject::Real(_) | RObject::Integer(_))) {
            groups.sort_by(|(a, ai), (b, bi)| {
                a.parse::<f64>()
                    .unwrap_or(0.0)
                    .total_cmp(&b.parse::<f64>().unwrap_or(0.0))
                    .then_with(|| ai[0].cmp(&bi[0]))
            });
        } else {
            groups.sort_by(|(a, _), (b, _)| a.cmp(b));
        }
        let ordered = groups
            .into_iter()
            .map(|(key, indexes)| (interner.intern_string(&key), indexes));
        let result: (Vec<_>, Vec<_>) = ordered.unzip();
        positions = result.1;
        result.0
    };
    let names_attr = get_attrib(heap, interner, x, "names");
    let group_values: Vec<_> = positions
        .iter()
        .map(|group| subset_positions(heap, interner, x, group, names_attr))
        .collect::<Result<_, _>>()?;
    let result = heap.alloc(RObject::List(group_values));
    let names_obj = heap.alloc(RObject::String(key_names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// single — the numeric constructor carrying the Csingle attribute marker
/// exactly as GNU's single-precision placeholder type.
pub fn single_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["length"])?;
    let len = bound[0]
        .and_then(|v| first_real(heap, v).ok())
        .unwrap_or(0.0)
        .max(0.0) as usize;
    let obj = heap.alloc(RObject::Real(vec![0.0; len]));
    let marker = heap.alloc(RObject::Logical(vec![1]));
    copy_with_attrib(heap, interner, obj, "Csingle", marker).map_err(RSignal::from)
}

/// Variadic argument collection shared by range/pmin/pmax: every unlabeled
/// argument is an input, the tagged na.rm strips NA positions.
pub fn collect_variadic_inputs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(Vec<ValueId>, bool, Vec<ValueId>), RSignal> {
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args: Vec<ValueId> = Vec::new();
    let mut na_rm = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        evaluated_args.push(value);
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("na.rm") {
            na_rm = matches!(
                heap.object(value),
                Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
            );
        } else {
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok((inputs, na_rm, evaluated_args))
}

/// Internal integer sequence kernel, following GNU R src/main/seq.c.
pub fn sequence_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, interner, args, caller_env, 4)?;
    let recycle = match first_as_logical(heap, values[3]) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(EvalError::TypeError("invalid 'recycle' argument").into()),
    };
    let len = |id| vector_length(heap, id).unwrap_or(0);
    let n = len(values[0]);
    let max_len = n.max(len(values[1])).max(len(values[2]));
    if !recycle
        && n > 0
        && n < max_len
        && matches!(heap.object(values[3]), Some(RObject::Integer(_)))
        && !heap.conditions.warned_sequence_recycle
    {
        heap.conditions.warned_sequence_recycle = true;
        signal_warning(
            heap,
            interner,
            &format!(
                "length(nvec) = {n} < {max_len} = max(length(from), length(by)) -- future R's default 'recycle = TRUE' will recycle 'nvec'"
            ),
            caller_env,
        )?;
    }
    let integer = |id, name| match heap.object(id) {
        Some(RObject::Integer(v)) => Ok(v.as_slice()),
        _ => Err(EvalError::Condition(format!(
            "'{name}' is not of mode integer"
        ))),
    };
    let lengths = integer(values[0], "nvec")?;
    let from = integer(values[1], "from")?;
    let by = integer(values[2], "by")?;
    if n == 0 || (recycle && (from.is_empty() || by.is_empty())) {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if from.is_empty() || by.is_empty() {
        let name = if from.is_empty() { "from" } else { "by" };
        return Err(EvalError::Condition(format!(
            "'{name}' has length 0, but not 'nvec'; 'recycle = TRUE' returns empty here"
        ))
        .into());
    }
    let groups = if recycle { max_len } else { n };
    let mut total = 0usize;
    for i in 0..groups {
        let count = usize::try_from(lengths[i % n]).map_err(|_| {
            EvalError::TypeError("'nvec' must be a vector of non-negative integers")
        })?;
        if count > 0 && from[i % from.len()] == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("'from' contains NAs").into());
        }
        if count > 1 && by[i % by.len()] == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("'by' contains NAs").into());
        }
        total = total
            .checked_add(count)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
    }
    heap.check_allocation(total, size_of::<i32>())?;
    let mut out = Vec::with_capacity(total);
    for i in 0..groups {
        let mut value = from[i % from.len()];
        let step = by[i % by.len()];
        for _ in 0..lengths[i % n] {
            out.push(value);
            value = value.wrapping_add(step);
        }
    }
    Ok(heap.alloc(RObject::Integer(out)))
}

/// rep.int(x, times) — pairwise element recycling with names dropped
/// exactly as GNU's internal repetition (unlike rep, which preserves them).
pub fn rep_int_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let result = rep_int_inner(heap, interner, args, caller_env)?;
    // GNU's do_rep_int factor stamping exactly — a factor source re-wraps
    // the repeated payload in the factor (or ordered/factor) class and the
    // original levels lattice, while non-factor attributes never carry.
    let Ok(operands) = eval_args(heap, interner, args, caller_env, 2) else {
        return Ok(result);
    };
    let source = operands[0];
    if !is_factor(heap, interner, source) {
        return Ok(result);
    }
    let ordered = matches!(
        get_attrib(heap, interner, source, "class"),
        Some(id) if matches!(
            heap.object(id),
            Some(RObject::String(vals)) if vals.iter().any(|v| interner.string_text(*v) == "ordered")
        )
    );
    let interned: Vec<r_core::intern::InternedStr> = if ordered {
        vec![
            interner.intern_string("ordered"),
            interner.intern_string("factor"),
        ]
    } else {
        vec![interner.intern_string("factor")]
    };
    let class_obj = heap.alloc(RObject::String(interned));
    let stamped =
        copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)?;
    if let Some(levels) = get_attrib(heap, interner, source, "levels") {
        let stamped =
            copy_with_attrib(heap, interner, stamped, "levels", levels).map_err(RSignal::from)?;
        return Ok(stamped);
    }
    Ok(stamped)
}

fn rep_int_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's times admission exactly: a numeric vector — non-vector input
    // names its type in the error; empty, NA, or negative elements are
    // invalid outright. Scalar times repeats the whole input; a times
    // vector matching the input length repeats elementwise.
    let times_vals: Vec<i64> = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            vals.iter().map(|&v| v as i64).collect()
        }
        Some(RObject::Real(vals)) => vals.iter().map(|&v| v as i64).collect(),
        // GNU's list arrangement exactly — a list-valued times unlists
        // elementwise exactly as replicate.c's numeric coercion arranges,
        // list(3) answering as the scalar 3 and list(2,1) as c(2,1).
        Some(RObject::List(items)) => {
            let mut out: Vec<i64> = Vec::new();
            let mut atomic = true;
            for item in items.clone() {
                match heap.object(item) {
                    Some(RObject::Integer(v)) | Some(RObject::Logical(v)) if v.len() == 1 => {
                        out.push(v[0] as i64)
                    }
                    Some(RObject::Real(v)) if v.len() == 1 => out.push(v[0] as i64),
                    _ => {
                        atomic = false;
                        break;
                    }
                }
            }
            if atomic {
                out
            } else {
                return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
            }
        }
        Some(RObject::Environment { .. }) => {
            return Err(EvalError::Condition(
                "invalid type (environment) for 'times' (must be a vector)".to_string(),
            )
            .into());
        }
        _ => {
            return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
        }
    };
    if times_vals.is_empty()
        || times_vals
            .iter()
            .any(|&t| t < 0 || t == r_core::object::NA_INTEGER as i64)
    {
        return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
    }
    // The input-type admission — environments and other non-vector forms
    // name their type exactly as GNU's replicate.c reports.
    if let Some(RObject::Environment { .. }) = heap.object(operands[0]) {
        return Err(EvalError::Condition(
            "attempt to replicate an object of type 'environment'".to_string(),
        )
        .into());
    }
    if times_vals.len() == 1 {
        return repeat_elements(heap, interner, operands[0], times_vals[0], true);
    }
    // Elementwise repetition — each element repeating its own count,
    // zipped exactly as GNU's times-vector lattice.
    macro_rules! elementwise {
        ($vals:expr, $variant:expr) => {{
            let vals = $vals;
            if times_vals.len() != vals.len() {
                return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
            }
            let mut out = Vec::new();
            for (i, &count) in times_vals.iter().enumerate() {
                for _ in 0..count.max(0) as usize {
                    out.push(vals[i].clone());
                }
            }
            return Ok(heap.alloc($variant(out)));
        }};
    }
    match heap.object(operands[0]).cloned() {
        Some(RObject::Integer(vals)) => elementwise!(vals, RObject::Integer),
        Some(RObject::Logical(vals)) => elementwise!(vals, RObject::Logical),
        Some(RObject::Real(vals)) => elementwise!(vals, RObject::Real),
        Some(RObject::String(vals)) => elementwise!(vals, RObject::String),
        Some(RObject::Raw(vals)) => elementwise!(vals, RObject::Raw),
        Some(RObject::Complex(vals)) => elementwise!(vals, RObject::Complex),
        Some(RObject::List(vals)) => elementwise!(vals, RObject::List),
        _ => Err(EvalError::Condition("invalid 'times' value".to_string()).into()),
    }
}

/// rep_len(x, length.out) — recycle or pad to the exact output length;
/// empty input fills the typed NA exactly as GNU.
pub fn rep_len_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's admission discipline exactly: length.out is a scalar —
    // multi-element or empty input is invalid outright — NA, non-finite
    // and negative-integer values are invalid, while a fractional
    // negative truncates toward zero first (rep_len(1L, -0.5) is
    // length zero, not an error).
    let raw_len: f64 = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            if vals.len() != 1 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            if vals[0] == r_core::object::NA_INTEGER {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            f64::from(vals[0])
        }
        Some(RObject::Real(vals)) => {
            if vals.len() != 1 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            vals[0]
        }
        _ => return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into()),
    };
    if raw_len.is_nan() || raw_len.is_infinite() {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let truncated = raw_len.trunc();
    if truncated < 0.0 {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let target = truncated as usize;
    // Pre-allocation admission — a target whose payload blows the host's
    // memory cap answers the memory-limit error instead of committing
    // the allocation, and anything past the Vec capacity ceiling is an
    // error rather than a raw-vec panic.
    let element_bytes = match heap.object(operands[0]) {
        Some(RObject::Complex(_)) => 16,
        Some(RObject::Integer(_) | RObject::Logical(_)) => 4,
        Some(RObject::Raw(_)) => 1,
        _ => 8,
    };
    heap.check_allocation(target, element_bytes)?;
    let value = operands[0];
    match heap.object(value).cloned() {
        Some(RObject::Integer(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; target])));
            }
            let out: Vec<i32> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(RObject::Logical(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; target])));
            }
            let out: Vec<i32> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(RObject::Real(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Real(vec![
                    f64::from_bits(
                        r_core::object::NA_REAL_BITS
                    );
                    target
                ])));
            }
            let out: Vec<f64> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Real(out)))
        }
        Some(RObject::String(vals)) => {
            let na_str = interner.intern_string("\0NA");
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::String(vec![na_str; target])));
            }
            let out: Vec<r_core::intern::InternedStr> =
                (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::Raw(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Raw(vec![0u8; target])));
            }
            let out: Vec<u8> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Raw(out)))
        }
        Some(RObject::Complex(vals)) => {
            let na = r_core::object::RComplex {
                r: f64::from_bits(r_core::object::NA_REAL_BITS),
                i: f64::from_bits(r_core::object::NA_REAL_BITS),
            };
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Complex(vec![na; target])));
            }
            let out: Vec<r_core::object::RComplex> =
                (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Complex(out)))
        }
        Some(RObject::List(vals)) => {
            // Empty input pads with NULL exactly as GNU — length.out NULL
            // elements, not a zero-length answer.
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::List(vec![ValueId::NIL; target])));
            }
            let out: Vec<ValueId> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::List(out)))
        }
        Some(RObject::Expression(vals)) => {
            // Expressions pad with NULL and recycle exactly as lists do —
            // GNU's expression vector shares the replication lattice.
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Expression(vec![ValueId::NIL; target])));
            }
            let out: Vec<ValueId> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Expression(out)))
        }
        // NULL and non-vector admissions exactly as GNU's replicate.c —
        // NULL cannot replicate to nonzero length, environments and other
        // non-vector forms reject outright.
        None => {
            if target == 0 {
                Ok(heap.alloc(RObject::Integer(Vec::new())))
            } else {
                Err(
                    EvalError::Condition("cannot replicate NULL to a non-zero length".to_string())
                        .into(),
                )
            }
        }
        Some(RObject::Nil) => {
            if target == 0 {
                Ok(heap.alloc(RObject::Integer(Vec::new())))
            } else {
                Err(
                    EvalError::Condition("cannot replicate NULL to a non-zero length".to_string())
                        .into(),
                )
            }
        }
        Some(_) => Err(EvalError::Condition("attempt to replicate non-vector".to_string()).into()),
    }
}

/// Elementwise pairwise repetition shared by rep.int — names dropped when
/// drop_names exactly as GNU's internal form.
pub fn repeat_elements(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    times: i64,
    drop_names: bool,
) -> EvalResult {
    let _ = interner;
    let _ = drop_names;
    let times = times.max(0) as usize;
    match heap.object(value).cloned() {
        Some(RObject::Integer(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(RObject::Logical(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(RObject::Real(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::Real(out)))
        }
        Some(RObject::String(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::Raw(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::Raw(out)))
        }
        Some(RObject::Complex(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::Complex(out)))
        }
        Some(RObject::List(vals)) => {
            let mut out = Vec::with_capacity(vals.len() * times);
            for _ in 0..times {
                out.extend_from_slice(&vals);
            }
            Ok(heap.alloc(RObject::List(out)))
        }
        _ => Ok(heap.alloc(RObject::Integer(Vec::new()))),
    }
}

/// Reverse any vector or list elementwise exactly as GNU's rev — names
/// and attributes reverse with their elements.
pub fn reverse_value(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId) -> EvalResult {
    let names_rev = |heap: &mut Heap,
                     interner: &mut SymbolInterner,
                     result: ValueId,
                     source: ValueId|
     -> EvalResult {
        if let Some(names_id) = get_attrib(heap, interner, source, "names")
            && let Some(RObject::String(vals)) = heap.object(names_id)
        {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let names_obj = heap.alloc(RObject::String(reversed));
            return copy_with_attrib(heap, interner, result, "names", names_obj)
                .map_err(Into::into);
        }
        Ok(result)
    };
    match heap.object(value) {
        Some(RObject::List(items)) => {
            let reversed: Vec<ValueId> = items.iter().rev().copied().collect();
            let result = heap.alloc(RObject::List(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::String(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::String(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Integer(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Integer(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Real(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Real(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Logical(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Logical(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Raw(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Raw(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Complex(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Complex(reversed));
            names_rev(heap, interner, result, value)
        }
        _ => Ok(value),
    }
}

/// Names for apply iteration exactly as GNU: pairlist inputs carry their
/// node tags, vectors their names attribute.
pub fn iteration_names(heap: &Heap, interner: &SymbolInterner, x: ValueId) -> Vec<String> {
    iteration_names_impl(heap, interner, x, true)
}

/// GNU's exact lattice: lapply never names by character values — the
/// USE.NAMES character arrangement belongs to sapply alone.
pub fn iteration_names_impl(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
    use_char_values: bool,
) -> Vec<String> {
    if matches!(heap.object(x), Some(RObject::Pairlist { .. })) {
        let mut out = Vec::new();
        let mut cursor = x;
        while let Some(RObject::Pairlist { cdr, tag, .. }) = heap.object(cursor) {
            let (cdr, tag) = (*cdr, *tag);
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => {
                    out.push(interner.symbol_name(*name).to_string());
                }
                _ => out.push(String::new()),
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        return out;
    }
    match get_attrib(heap, interner, x, "names") {
        Some(n) => string_vec(heap, interner, n),
        // GNU's USE.NAMES arrangement exactly — character inputs without
        // names contribute their own values as the iteration lattice.
        None => match heap.object(x) {
            Some(RObject::String(vals)) if use_char_values => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        },
    }
}

pub(super) fn vector_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // vector(mode, length) — the mode selects the zero-filled
    // atomic or list shape exactly as GNU.
    let mut mode = String::new();
    let mut length = 0usize;
    let mut positional = 0usize;
    let mut cursor = args;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("mode") => {
                if let Some(RObject::String(vals)) = heap.object(value)
                    && let Some(first) = vals.first()
                {
                    mode = interner.string_text(*first).to_string();
                }
            }
            Some("length") => {
                length = numeric_vector(heap, value).first().copied().unwrap_or(0.0) as usize
            }
            _ => {
                positional += 1;
                if positional == 1 {
                    if let Some(RObject::String(vals)) = heap.object(value)
                        && let Some(first) = vals.first()
                    {
                        mode = interner.string_text(*first).to_string();
                    }
                } else if positional == 2 {
                    length = numeric_vector(heap, value).first().copied().unwrap_or(0.0) as usize;
                }
            }
        }
        cursor = next;
    }
    let element_bytes = match mode.as_str() {
        "complex" => 16,
        "double" | "numeric" | "character" | "list" => 8,
        "raw" => 1,
        _ => 4,
    };
    heap.check_allocation(length, element_bytes)?;
    let body = match mode.as_str() {
        "logical" => RObject::Logical(vec![0; length]),
        "integer" => RObject::Integer(vec![0; length]),
        "numeric" | "double" => RObject::Real(vec![0.0; length]),
        "complex" => RObject::Complex(vec![r_core::object::RComplex { r: 0.0, i: 0.0 }; length]),
        "character" => RObject::String(vec![interner.intern_string(""); length]),
        "raw" => RObject::Raw(vec![0u8; length]),
        "list" => RObject::List(vec![ValueId::NIL; length]),
        _ => RObject::Logical(vec![0; length]),
    };
    Ok(heap.alloc(body))
}

pub(super) fn gl_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Factor generator: n levels each repeated k times, cycling to
    // the requested length exactly as GNU's replicated grid.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), v))
            }
            _ => positional.push(v),
        }
        cursor = next;
    }
    // GNU's argument matching exactly as the closure lattice arranges:
    // exact tags win first, then a tag that prefixes exactly one formal
    // matches partially — seq(-pi, pi, len = 8) reaches length.out
    // exactly as GNU — while ambiguous prefixes match nothing.
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(hit) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(hit);
        }
        let partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| name.starts_with(n.as_str()) && n.len() < name.len())
            .map(|(_, v)| *v)
            .collect();
        if partials.len() == 1 {
            return Some(partials[0]);
        }
        positional.get(position).copied()
    };
    // GNU's validation matrix exactly: negative or missing counts
    // error with the parameter-specific texts before construction.
    let n_raw = match lookup("n", 0) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => return Err(EvalError::TypeError("gl requires n").into()),
    };
    if n_raw.is_nan() || n_raw < 0.0 {
        return Err(EvalError::Condition(
            "argument must be coercible to non-negative integer".to_string(),
        )
        .into());
    }
    let n_levels = n_raw as usize;
    let k_raw = match lookup("k", 1) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => 1.0,
    };
    if k_raw.is_nan() || k_raw < 0.0 {
        return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
    }
    let k = k_raw as usize;
    let len_raw = match lookup("length", 2) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => (n_levels * k) as f64,
    };
    if len_raw.is_nan() || len_raw < 0.0 {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let total_len = len_raw as usize;
    let labels: Vec<String> = match lookup("labels", 3) {
        Some(v) => {
            let texts = string_vec(heap, interner, v);
            if texts.is_empty() {
                (1..=n_levels).map(|i| i.to_string()).collect()
            } else {
                texts
            }
        }
        None => (1..=n_levels).map(|i| i.to_string()).collect(),
    };
    let ordered_flag = match lookup("ordered", 4) {
        Some(v) => match heap.object(v) {
            Some(RObject::Logical(vals))
                if vals.first().copied().unwrap_or(0) == r_core::object::NA_INTEGER =>
            {
                return Err(EvalError::Condition(
                    "missing value where TRUE/FALSE needed".to_string(),
                )
                .into());
            }
            _ => logical_scalar(heap, v),
        },
        None => false,
    };
    // Cycling exactly as GNU: position i is level ((i / k) mod n)+1.
    let codes: Vec<i32> = (0..total_len)
        .map(|i| {
            if n_levels == 0 {
                r_core::object::NA_INTEGER
            } else {
                ((i / k.max(1)) % n_levels) as i32 + 1
            }
        })
        .collect();
    let result = heap.alloc(RObject::Integer(codes));
    let active_labels: Vec<&String> = labels.iter().take(n_levels).collect();
    for j in 1..active_labels.len() {
        if active_labels[..j].contains(&active_labels[j]) {
            return Err(
                EvalError::Condition(format!("factor level [{}] is duplicated", j + 1)).into(),
            );
        }
    }
    let interned: Vec<_> = active_labels
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_texts: Vec<&str> = if ordered_flag {
        vec!["ordered", "factor"]
    } else {
        vec!["factor"]
    };
    let class_interned: Vec<_> = class_texts
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let class_obj = heap.alloc(RObject::String(class_interned));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn head_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // First/last n elements (or rows/margins for matrices, arrays, and
    // data.frames) exactly as GNU's utils::head / utils::tail.
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "n", "keepnums", "addrownums"],
    )?;
    let x = match bound[0] {
        Some(v) => v,
        None => return Err(EvalError::TypeError("head/tail require an object").into()),
    };
    let n_vec: Vec<Option<i64>> = match bound[1] {
        Some(v) => match heap.object(v) {
            Some(RObject::Integer(vals)) => vals
                .iter()
                .map(|&k| {
                    if k == r_core::object::NA_INTEGER {
                        None
                    } else {
                        Some(k as i64)
                    }
                })
                .collect(),
            Some(RObject::Real(vals)) => vals
                .iter()
                .map(|&f| if f.is_nan() { None } else { Some(f as i64) })
                .collect(),
            _ => vec![Some(first_real(heap, v).map_err(RSignal::from)? as i64)],
        },
        None => vec![Some(6)],
    };
    let keepnums = match bound[2].or(bound[3]) {
        Some(v) => logical_scalar(heap, v),
        None => true,
    };
    let is_classed = get_attrib(heap, interner, x, "class").is_some();
    let is_df = class_contains(heap, interner, x, "data.frame");
    let dims: Option<Vec<i32>> =
        get_attrib(heap, interner, x, "dim").and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) if !v.is_empty() => Some(v.clone()),
            _ => None,
        });
    if let Some(dims) = dims
        && dims.len() >= 2
    {
        let mut sels: Vec<Option<Vec<i32>>> = Vec::with_capacity(dims.len());
        for (k, &di_i32) in dims.iter().enumerate() {
            let di = di_i32.max(0) as i64;
            if let Some(Some(ni)) = n_vec.get(k).copied() {
                let count = if ni < 0 {
                    (di + ni).max(0)
                } else {
                    ni.min(di).max(0)
                } as usize;
                let sel: Vec<i32> = if id == HEAD_FN {
                    (1..=count as i32).collect()
                } else {
                    let start = (di as usize).saturating_sub(count) + 1;
                    (start as i32..=di as i32).collect()
                };
                sels.push(Some(sel));
            } else {
                sels.push(None);
            }
        }
        // Build `x[sel_1, sel_2, ..., drop = FALSE]`
        let drop_sym = interner.intern_symbol("drop");
        let drop_tag = heap.alloc(RObject::Symbol {
            name: drop_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let drop_false = heap.alloc(RObject::Logical(vec![0]));
        let mut tail_args = heap.alloc(RObject::Pairlist {
            car: drop_false,
            cdr: ValueId::NIL,
            tag: drop_tag,
        });
        for sel in sels.iter().rev() {
            let idx_val = match sel {
                Some(indices) => heap.alloc(RObject::Integer(indices.clone())),
                None => ValueId::MISSING,
            };
            tail_args = heap.alloc(RObject::Pairlist {
                car: idx_val,
                cdr: tail_args,
                tag: ValueId::NIL,
            });
        }
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: tail_args,
            tag: ValueId::NIL,
        });
        let mut ans = call_primitive(heap, interner, SUBSET, sub_args, caller_env)?;
        if id == TAIL_FN && keepnums {
            let existing_dn: Vec<ValueId> = match get_attrib(heap, interner, ans, "dimnames") {
                Some(dn_id) => match heap.object(dn_id) {
                    Some(RObject::List(parts)) => parts.clone(),
                    _ => vec![ValueId::NIL; dims.len()],
                },
                None => vec![ValueId::NIL; dims.len()],
            };
            let mut new_dn = existing_dn;
            if new_dn.len() < dims.len() {
                new_dn.resize(dims.len(), ValueId::NIL);
            }
            let mut changed = false;
            for (k, sel) in sels.iter().enumerate() {
                if let Some(indices) = sel
                    && drop_value_is_null(heap, new_dn[k])
                {
                    let raw_labels: Vec<String> = match k {
                        0 => {
                            let raw: Vec<String> =
                                indices.iter().map(|i| format!("[{i},]")).collect();
                            let max_w = raw.iter().map(|s| s.len()).max().unwrap_or(0);
                            raw.into_iter().map(|s| format!("{s:>max_w$}")).collect()
                        }
                        1 => indices.iter().map(|i| format!("[,{i}]")).collect(),
                        _ => indices.iter().map(|i| i.to_string()).collect(),
                    };
                    let interned: Vec<_> = raw_labels
                        .iter()
                        .map(|s| interner.intern_string(s))
                        .collect();
                    new_dn[k] = heap.alloc(RObject::String(interned));
                    changed = true;
                }
            }
            if changed {
                let dn_obj = heap.alloc(RObject::List(new_dn));
                ans = copy_with_attrib(heap, interner, ans, "dimnames", dn_obj)
                    .map_err(RSignal::from)?;
            }
        }
        return Ok(ans);
    }
    if is_df {
        let nrow = match heap.object(x) {
            Some(RObject::List(cols)) if !cols.is_empty() => {
                vector_length(heap, cols[0]).unwrap_or(0) as i64
            }
            _ => get_attrib(heap, interner, x, "row.names")
                .and_then(|rn| vector_length(heap, rn))
                .unwrap_or(0) as i64,
        };
        let n = n_vec.first().copied().flatten().unwrap_or(6);
        let count = if n < 0 {
            (nrow + n).max(0)
        } else {
            n.min(nrow).max(0)
        } as usize;
        let sel: Vec<i32> = if id == HEAD_FN {
            (1..=count as i32).collect()
        } else {
            let start = (nrow as usize).saturating_sub(count) + 1;
            (start as i32..=nrow as i32).collect()
        };
        let drop_sym = interner.intern_symbol("drop");
        let drop_tag = heap.alloc(RObject::Symbol {
            name: drop_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let drop_false = heap.alloc(RObject::Logical(vec![0]));
        let drop_node = heap.alloc(RObject::Pairlist {
            car: drop_false,
            cdr: ValueId::NIL,
            tag: drop_tag,
        });
        let col_node = heap.alloc(RObject::Pairlist {
            car: ValueId::MISSING,
            cdr: drop_node,
            tag: ValueId::NIL,
        });
        let row_val = heap.alloc(RObject::Integer(sel));
        let row_node = heap.alloc(RObject::Pairlist {
            car: row_val,
            cdr: col_node,
            tag: ValueId::NIL,
        });
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: row_node,
            tag: ValueId::NIL,
        });
        return call_primitive(heap, interner, SUBSET, sub_args, caller_env);
    }
    let n = n_vec.first().copied().flatten().unwrap_or(6);
    let is_language_like = matches!(
        heap.object(x),
        Some(RObject::Language { .. } | RObject::Pairlist { .. } | RObject::Expression(_))
    );
    if is_classed || is_language_like {
        let x_prom = heap.alloc(RObject::Promise {
            expr: x,
            env: caller_env,
            value: x,
        });
        let len_arg = heap.alloc(RObject::Pairlist {
            car: x_prom,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let len_val = call_primitive(heap, interner, LENGTH, len_arg, caller_env)?;
        let len = first_real(heap, len_val).unwrap_or(0.0) as i64;
        let count = if n < 0 {
            (len + n).max(0)
        } else {
            n.min(len).max(0)
        } as usize;
        let indices: Vec<i32> = if id == HEAD_FN {
            (1..=count as i32).collect()
        } else {
            let start = (len as usize).saturating_sub(count) + 1;
            (start as i32..=len as i32).collect()
        };
        let idx_val = heap.alloc(RObject::Integer(indices));
        let idx_node = heap.alloc(RObject::Pairlist {
            car: idx_val,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x_prom,
            cdr: idx_node,
            tag: ValueId::NIL,
        });
        return call_primitive(heap, interner, SUBSET, sub_args, caller_env);
    }
    let len = vector_length(heap, x).unwrap_or(0) as i64;
    let count = if n < 0 {
        (len + n).max(0)
    } else {
        n.min(len).max(0)
    } as usize;
    let positions: Vec<usize> = if id == HEAD_FN {
        (0..count).collect()
    } else {
        ((len as usize).saturating_sub(count)..(len as usize)).collect()
    };
    let names: Vec<String> = match get_attrib(heap, interner, x, "names") {
        Some(idv) => string_vec(heap, interner, idv),
        None => Vec::new(),
    };
    let out = match heap.object(x).cloned() {
        Some(RObject::List(items)) => {
            let picked: Vec<ValueId> = positions
                .iter()
                .filter_map(|i| items.get(*i).copied())
                .collect();
            heap.alloc(RObject::List(picked))
        }
        _ => extract_positions(heap, interner, x, &positions)?,
    };
    if !names.is_empty() {
        let sliced: Vec<_> = positions
            .iter()
            .filter_map(|i| names.get(*i))
            .map(|s| interner.intern_string(s))
            .collect();
        if sliced.len() == positions.len() {
            let names_obj = heap.alloc(RObject::String(sliced));
            return copy_with_attrib(heap, interner, out, "names", names_obj)
                .map_err(RSignal::from);
        }
    }
    Ok(out)
}

fn drop_value_is_null(heap: &Heap, value: ValueId) -> bool {
    value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil))
}

fn drop_dimnames_parts(heap: &Heap, dimnames: ValueId) -> Vec<ValueId> {
    if drop_value_is_null(heap, dimnames) {
        return Vec::new();
    }
    match heap.object(dimnames) {
        Some(RObject::List(parts)) => parts.clone(),
        _ => Vec::new(),
    }
}

/// GNU's dimnames lattice is canonical before DropDims runs: zero-length
/// margin-name vectors are represented as NULL rather than as empty character
/// vectors. Treat both forms as absent here as well so malformed intermediate
/// objects cannot leak a zero-length names attribute that GNU never exposes.
fn drop_dimname_part_is_null(heap: &Heap, value: ValueId) -> bool {
    drop_value_is_null(heap, value) || vector_length(heap, value) == Some(0)
}

fn drop_selected_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source_names: ValueId,
    retained: &[usize],
) -> ValueId {
    let source = string_vec(heap, interner, source_names);
    let selected: Vec<r_core::intern::InternedStr> = retained
        .iter()
        .map(|index| {
            interner.intern_string(source.get(*index).map(String::as_str).unwrap_or("\0NA"))
        })
        .collect();
    heap.alloc(RObject::String(selected))
}

pub(super) fn drop_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU array.c DropDims exactly: dimensions of extent 1 vanish. Vector
    // results take names from the single non-unit margin; length-one results
    // are ambiguous and take names only when exactly one dimnames component is
    // non-NULL. Lower-dimensional arrays retain only non-unit margins, carry
    // dimnames only when at least one retained component is non-NULL, and
    // subset any names carried by the dim vector or dimnames list itself.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands[0];
    let dim_attr = match get_attrib(heap, interner, x, "dim") {
        Some(dim) => dim,
        None => return Ok(x),
    };
    let dims: Vec<i32> = match heap.object(dim_attr) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => return Ok(x),
    };
    let retained: Vec<usize> = (0..dims.len()).filter(|&index| dims[index] != 1).collect();
    if retained.len() == dims.len() {
        return Ok(x);
    }

    let dimnames = get_attrib(heap, interner, x, "dimnames").unwrap_or(ValueId::NIL);
    let dimnames_parts = drop_dimnames_parts(heap, dimnames);
    let dimnames_part =
        |margin: usize| -> ValueId { dimnames_parts.get(margin).copied().unwrap_or(ValueId::NIL) };

    // Strip dim first, then reattach the reduced shape. Clearing names below
    // is deliberate even when no replacement names survive: DropDims writes
    // the names slot unconditionally for vector results, so pre-existing vector
    // names never leak through a dimensional squeeze.
    let stripped =
        copy_with_attrib(heap, interner, x, "dim", ValueId::NIL).map_err(RSignal::from)?;
    let stripped = copy_with_attrib(heap, interner, stripped, "dimnames", ValueId::NIL)
        .map_err(RSignal::from)?;

    if retained.len() <= 1 {
        let mut newnames = ValueId::NIL;
        if !drop_value_is_null(heap, dimnames) {
            if vector_length(heap, x).unwrap_or(0) != 1 {
                if let Some(margin) = retained.first().copied() {
                    let part = dimnames_part(margin);
                    if !drop_dimname_part_is_null(heap, part) {
                        newnames = part;
                    }
                }
            } else {
                let non_null: Vec<usize> = (0..dims.len())
                    .filter(|margin| !drop_dimname_part_is_null(heap, dimnames_part(*margin)))
                    .collect();
                if non_null.len() == 1 {
                    newnames = dimnames_part(non_null[0]);
                }
            }
        }
        return copy_with_attrib(heap, interner, stripped, "names", newnames)
            .map_err(RSignal::from);
    }

    let kept_dims: Vec<i32> = retained.iter().map(|&index| dims[index]).collect();
    let mut new_dim = heap.alloc(RObject::Integer(kept_dims));
    if let Some(dim_names) = get_attrib(heap, interner, dim_attr, "names") {
        let selected = drop_selected_names(heap, interner, dim_names, &retained);
        new_dim =
            copy_with_attrib(heap, interner, new_dim, "names", selected).map_err(RSignal::from)?;
    }
    let mut out =
        copy_with_attrib(heap, interner, stripped, "dim", new_dim).map_err(RSignal::from)?;

    let have_names = retained
        .iter()
        .any(|margin| !drop_dimname_part_is_null(heap, dimnames_part(*margin)));
    if have_names {
        let kept_entries: Vec<ValueId> = retained
            .iter()
            .map(|margin| dimnames_part(*margin))
            .collect();
        let mut new_dimnames = heap.alloc(RObject::List(kept_entries));
        if let Some(dimnames_names) = get_attrib(heap, interner, dimnames, "names") {
            let selected = drop_selected_names(heap, interner, dimnames_names, &retained);
            new_dimnames = copy_with_attrib(heap, interner, new_dimnames, "names", selected)
                .map_err(RSignal::from)?;
        }
        out = copy_with_attrib(heap, interner, out, "dimnames", new_dimnames)
            .map_err(RSignal::from)?;
    }
    Ok(out)
}

pub(super) fn list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Variadic: every evaluated operand becomes one list element;
    // tags attach as the names attribute exactly as GNU.
    // Later arguments may run arbitrary R (including gc()). Keep both
    // the spliced promise spine and every completed element reachable.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut items = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", items.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        roots.protect(evaluated);
        let item = force_if_promise(heap, interner, evaluated)?;
        if item != evaluated {
            roots.protect(item);
        }
        items.push(item);
        tags.push(tag_name);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let value = heap.alloc(RObject::List(items));
    if tags.iter().any(|t| t.is_some()) {
        let names: Vec<r_core::intern::InternedStr> = tags
            .iter()
            .map(|t| interner.intern_string(t.as_deref().unwrap_or("")))
            .collect();
        let names_vec = heap.alloc(RObject::String(names));
        return copy_with_attrib(heap, interner, value, "names", names_vec).map_err(RSignal::from);
    }
    Ok(value)
}
