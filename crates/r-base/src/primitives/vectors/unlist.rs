use super::*;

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
