use super::*;

/// Level derivation orders levels through GNU's Scollate —
/// the session's LC_COLLATE locale decides between exact unsigned byte
/// order (C/POSIX, where a level "NA" precedes lowercase letters) and the
/// UTF-8 locale families' alphabetic collation (where "NA" follows them).
/// See r_core::locale::scollate_cmp_bytes for the comparison itself.
fn gnu_collate_cmp_bytes(heap: &Heap, left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    r_core::locale::scollate_cmp_bytes(&heap.io.locale_collate, left, right)
}

fn gnu_collate_cmp_text(heap: &Heap, left: &str, right: &str) -> std::cmp::Ordering {
    gnu_collate_cmp_bytes(heap, left.as_bytes(), right.as_bytes())
}

/// Dense integer groups need only one slot per possible level. Limit the
/// scratch space by both input length and a fixed cap for sparse keys.
fn integer_factor(values: &[i32]) -> (Vec<i32>, Vec<i32>) {
    use r_core::object::NA_INTEGER;
    let (min, max) = values
        .iter()
        .copied()
        .filter(|&x| x != NA_INTEGER)
        .fold((i32::MAX, i32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    if min > max {
        return (vec![NA_INTEGER; values.len()], Vec::new());
    }
    let width = (i64::from(max) - i64::from(min) + 1) as usize;
    if width <= values.len().min(65536) {
        let mut index = vec![0; width];
        for &x in values {
            if x != NA_INTEGER {
                index[(x - min) as usize] = 1;
            }
        }
        let mut levels = Vec::new();
        for (i, code) in index.iter_mut().enumerate() {
            if *code != 0 {
                levels.push(min + i as i32);
                *code = levels.len() as i32;
            }
        }
        let codes = values
            .iter()
            .map(|&x| {
                if x == NA_INTEGER {
                    NA_INTEGER
                } else {
                    index[(x - min) as usize]
                }
            })
            .collect();
        return (codes, levels);
    }
    let mut levels: Vec<_> = values
        .iter()
        .copied()
        .filter(|&value| value != r_core::object::NA_INTEGER)
        .collect();
    levels.sort_unstable();
    levels.dedup();
    let codes = values
        .iter()
        .map(|value| {
            levels
                .binary_search(value)
                .map_or(r_core::object::NA_INTEGER, |index| index as i32 + 1)
        })
        .collect();
    (codes, levels)
}

/// `factor(x)`: character input recodes to integer positions into the
/// sorted unique levels — GNU's integer-codes-plus-labels object shape with
/// class and levels attributes exactly.
pub fn factor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU factor's x default is character(); the zero-length construction
    // is the integer-coded empty factor with an empty character level set.
    // This is also the NULL case after factor's x <- character()
    // normalization, so factor() and factor(NULL) are identical.
    if args == ValueId::NIL {
        return finish_factor(heap, interner, Vec::new(), Vec::new(), false);
    }
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?;
    if data_frame_shape(heap, interner, operands[0]).is_some() {
        // A frame's list payload cannot supply level labels. Reuse GNU's
        // closure with x already forced and the remaining arguments lazy.
        let helper = interner.intern_symbol(".factorFrame");
        let function = heap
            .packages
            .base_env_id
            .and_then(|base| r_core::env::lookup_in_frame(heap, base, helper))
            .ok_or(EvalError::TypeError("missing base factor implementation"))?
            .value;
        let (expr, cdr, tag) =
            pairlist_parts(heap, args).ok_or(EvalError::TypeError("invalid factor arguments"))?;
        let car = heap.alloc(RObject::Promise {
            expr,
            env: caller_env,
            value: operands[0],
        });
        let actuals = roots.protect(heap.alloc(RObject::Pairlist { car, cdr, tag }));
        let call = roots.protect(heap.alloc(RObject::Language {
            car: function,
            cdr: actuals,
            tag: ValueId::NIL,
        }));
        return eval(heap, interner, call, caller_env);
    }
    if matches!(
        pairlist_parts(heap, args),
        Some((_, ValueId::NIL, ValueId::NIL))
    ) && let Some(slot) = heap.get(operands[0])
        && slot.attrib == ValueId::NIL
        && let RObject::Integer(values) = &slot.body
    {
        heap.check_allocation(values.len(), size_of::<i32>())?;
        let (codes, levels) = integer_factor(values);
        let labels = levels
            .into_iter()
            .map(|value| interner.intern_string(&value.to_string()))
            .collect();
        return finish_factor(heap, interner, codes, labels, false);
    }
    if matches!(
        pairlist_parts(heap, args),
        Some((_, ValueId::NIL, ValueId::NIL))
    ) && let Some(slot) = heap.get(operands[0])
        && slot.attrib == ValueId::NIL
        && let RObject::String(values) = &slot.body
        && values
            .iter()
            .all(|&value| interner.string_bytes(value).is_ascii())
    {
        // ASCII values share canonical interned handles. Sort each distinct
        // level once and use the handles directly to recode the rows.
        let mut positions = std::collections::HashMap::new();
        let mut labels: Vec<_> = values
            .iter()
            .copied()
            .filter(|&value| {
                interner.string_bytes(value) != b"\0NA" && positions.insert(value, 0).is_none()
            })
            .collect();
        // Without uppercase ASCII, both the byte comparator and the
        // session's case-folding comparator give the same total order.
        if labels
            .iter()
            .all(|&id| !interner.string_bytes(id).iter().any(u8::is_ascii_uppercase))
        {
            labels.sort_unstable_by_key(|&id| interner.string_bytes(id));
        } else {
            labels.sort_unstable_by(|&left, &right| {
                gnu_collate_cmp_bytes(
                    heap,
                    interner.string_bytes(left),
                    interner.string_bytes(right),
                )
            });
        }
        for (i, &label) in labels.iter().enumerate() {
            positions.insert(label, i as i32 + 1);
        }
        let codes = values
            .iter()
            .map(|label| {
                positions
                    .get(label)
                    .copied()
                    .unwrap_or(r_core::object::NA_INTEGER)
            })
            .collect();
        return finish_factor(heap, interner, codes, labels, false);
    }
    // GNU coerces the input to character before deriving levels, matching
    // as.character — integer and real payloads format through the same
    // scalar discipline, logicals through TRUE/FALSE.
    let texts = {
        let direct = string_vec(heap, interner, operands[0]);
        // factor input coerces through its level labels, matching GNU's
        // asCharacterFactor — integer codes never become the
        // character payload itself. This is also what table's manual
        // addNA refacttoring relies upon.
        if is_factor(heap, interner, operands[0])
            && let Some(levels_id) = get_attrib(heap, interner, operands[0], "levels")
            && let Some(RObject::Integer(codes)) = heap.object(operands[0])
        {
            let levels = string_vec(heap, interner, levels_id);
            codes
                .iter()
                .map(|&code| {
                    if code == r_core::object::NA_INTEGER
                        || code < 1
                        || code as usize > levels.len()
                    {
                        "\0NA".to_string()
                    } else {
                        levels[(code - 1) as usize].clone()
                    }
                })
                .collect::<Vec<_>>()
        } else {
            match heap.object(operands[0]) {
                Some(RObject::Integer(v)) if !v.is_empty() && direct.len() < v.len() => v
                    .iter()
                    .map(|x| {
                        if *x == r_core::object::NA_INTEGER {
                            "\0NA".to_string()
                        } else {
                            x.to_string()
                        }
                    })
                    .collect(),
                Some(RObject::Real(v)) if !v.is_empty() && direct.len() < v.len() => v
                    .iter()
                    .map(|x| {
                        // GNU coerces through as.character — the pinned
                        // DBL_DIG rendering from StringFromReal, never the
                        // shortest round-trip text. NA alone is the missing
                        // sentinel; every other NaN payload produces the literal
                        // "NaN" level text (matching factor(c(NaN, 1))),
                        // and Inf renders capitalized as in EncodeReal0.
                        if x.to_bits() == r_core::object::NA_REAL_BITS {
                            "\0NA".to_string()
                        } else {
                            r_core::print::format_real_scalar_d(*x, 15)
                        }
                    })
                    .collect(),
                Some(RObject::Logical(v)) if !v.is_empty() && direct.len() < v.len() => v
                    .iter()
                    .map(|x| {
                        if *x == r_core::object::NA_INTEGER {
                            "\0NA".to_string()
                        } else if *x != 0 {
                            "TRUE".to_string()
                        } else {
                            "FALSE".to_string()
                        }
                    })
                    .collect(),
                _ => direct,
            }
        }
    };
    // A tagged levels argument supplies the level set verbatim — order and
    // empties included — exactly as GNU; otherwise levels derive sorted
    // from the data.
    let mut tagged_levels: Option<Vec<String>> = None;
    let mut labels_arg = None;
    let mut ordered = is_ordered_classed(heap, interner, operands[0]);
    // GNU's exclude semantics exactly: the tagged argument lists values
    // removed from the level set, NA excluded by default. exclude absent
    // NA — the empty string, NULL — and missing values materialize as an
    // explicit NA level printing <NA>.
    let mut exclude: Option<Vec<String>> = None;
    let mut cursor = args;
    let mut positional = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.is_none() {
            positional += 1;
        }
        if (tag_name.as_deref() == Some("levels")) || (tag_name.is_none() && positional == 2) {
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            tagged_levels = if v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil)) {
                Some(match heap.object(v) {
                    Some(RObject::Integer(vals)) => vals
                        .iter()
                        .map(|x| {
                            if *x == r_core::object::NA_INTEGER {
                                "\0NA".to_string()
                            } else {
                                x.to_string()
                            }
                        })
                        .collect(),
                    Some(RObject::Real(vals)) => vals
                        .iter()
                        .map(|x| {
                            if x.to_bits() == r_core::object::NA_REAL_BITS {
                                "\0NA".to_string()
                            } else {
                                r_core::print::format_real_scalar_d(*x, 15)
                            }
                        })
                        .collect(),
                    Some(RObject::Logical(vals)) => vals
                        .iter()
                        .map(|x| {
                            if *x == r_core::object::NA_INTEGER {
                                "\0NA".to_string()
                            } else if *x != 0 {
                                "TRUE".to_string()
                            } else {
                                "FALSE".to_string()
                            }
                        })
                        .collect(),
                    _ => strings_of_value(heap, interner, v)
                        .map_err(RSignal::from)?
                        .iter()
                        .map(|id| interner.string_text(*id).to_string())
                        .collect(),
                })
            } else {
                None
            };
        }
        if (tag_name.as_deref() == Some("labels")) || (tag_name.is_none() && positional == 3) {
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            if v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil)) {
                labels_arg = Some(strings_of_value(heap, interner, v)?);
            }
        }
        if (tag_name.as_deref() == Some("ordered")) || (tag_name.is_none() && positional == 5) {
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            ordered = logical_scalar(heap, v);
        }
        if (tag_name.as_deref() == Some("exclude")) || (tag_name.is_none() && positional == 4) {
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            if v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil)) {
                // exclude participates after as.character coercion as in
                // factor(); numeric NA/NaN both denote the
                // missing-value exclusion sentinel.
                // A factor-valued exclude coerces through its level
                // labels, matching GNU's match(levels, exclude)
                // — as.character maps the integer codes before matching,
                // never the raw codes themselves.
                let as_factor_labels = if is_factor(heap, interner, v)
                    && let Some(levels_id) = get_attrib(heap, interner, v, "levels")
                    && let Some(RObject::Integer(codes)) = heap.object(v)
                {
                    let labels = string_vec(heap, interner, levels_id);
                    Some(
                        codes
                            .iter()
                            .map(|&code| {
                                if code == r_core::object::NA_INTEGER
                                    || code < 1
                                    || code as usize > labels.len()
                                {
                                    "\0NA".to_string()
                                } else {
                                    labels[(code - 1) as usize].clone()
                                }
                            })
                            .collect::<Vec<String>>(),
                    )
                } else {
                    None
                };
                exclude = Some(if let Some(labels) = as_factor_labels {
                    labels
                } else {
                    match heap.object(v) {
                        Some(RObject::Integer(vals)) => vals
                            .iter()
                            .map(|x| {
                                if *x == r_core::object::NA_INTEGER {
                                    "\0NA".to_string()
                                } else {
                                    x.to_string()
                                }
                            })
                            .collect(),
                        Some(RObject::Real(vals)) => vals
                            .iter()
                            .map(|x| {
                                // Numeric exclusion matches through the same
                                // as.character text representation used for the
                                // level set — NA denoting the missing-value
                                // sentinel while NaN excludes only the genuine
                                // "NaN" level, matching factor's
                                // match(levels, exclude).
                                if x.to_bits() == r_core::object::NA_REAL_BITS {
                                    "\0NA".to_string()
                                } else {
                                    r_core::print::format_real_scalar_d(*x, 15)
                                }
                            })
                            .collect(),
                        Some(RObject::Logical(vals)) => vals
                            .iter()
                            .map(|x| {
                                if *x == r_core::object::NA_INTEGER {
                                    "\0NA".to_string()
                                } else if *x != 0 {
                                    "TRUE".to_string()
                                } else {
                                    "FALSE".to_string()
                                }
                            })
                            .collect(),
                        _ => string_vec(heap, interner, v),
                    }
                });
            } else {
                exclude = Some(Vec::new());
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let exclude_set = exclude.unwrap_or_else(|| vec!["\0NA".to_string()]);
    let na_included = !exclude_set.iter().any(|e| e == "\0NA");
    let mut levels: Vec<String> = match tagged_levels {
        Some(ls) => ls
            .into_iter()
            .filter(|s| !exclude_set.contains(s))
            .collect(),
        None => {
            // GNU orders the unique input before character coercion:
            // `y <- unique(x); ind <- order(y); levels <- unique(as.character(y)[ind])`.
            // Numeric-backed classes such as difftime, Date, POSIXct, and ts
            // order by their underlying numeric values while preserving their
            // character labels from `texts`.
            let mut ls: Vec<String> = if is_factor(heap, interner, operands[0])
                && let Some(levels) = get_attrib(heap, interner, operands[0], "levels")
                && let Some(RObject::Integer(codes)) = heap.object(operands[0])
            {
                // GNU orders a factor by its integer codes (`order(unique(x))`)
                // before converting to labels. An explicit NA level with an
                // integer code keeps its code position, while genuinely missing
                // `NA_integer_` codes sort last and are appended below if
                // `na_included`.
                let present_codes: std::collections::HashSet<i32> = codes
                    .iter()
                    .copied()
                    .filter(|&c| c != r_core::object::NA_INTEGER)
                    .collect();
                string_vec(heap, interner, levels)
                    .into_iter()
                    .enumerate()
                    .filter(|(idx, level)| {
                        (na_included || level != "\0NA")
                            && present_codes.contains(&(*idx as i32 + 1))
                    })
                    .map(|(_, level)| level)
                    .collect()
            } else {
                match heap.object(operands[0]) {
                    Some(RObject::Integer(values)) if texts.len() == values.len() => {
                        let mut pairs: Vec<(i32, &str)> = values
                            .iter()
                            .zip(texts.iter())
                            .filter(|&(&v, t)| v != r_core::object::NA_INTEGER && t != "\0NA")
                            .map(|(&v, t)| (v, t.as_str()))
                            .collect();
                        pairs.sort_by_key(|&(v, _)| v);
                        let mut seen = std::collections::HashSet::new();
                        let mut derived = Vec::new();
                        for (_, text) in pairs {
                            if seen.insert(text) {
                                derived.push(text.to_string());
                            }
                        }
                        derived
                    }
                    Some(RObject::Real(values)) if texts.len() == values.len() => {
                        let mut pairs: Vec<(f64, &str)> = values
                            .iter()
                            .zip(texts.iter())
                            .filter(|&(&v, t)| {
                                v.to_bits() != r_core::object::NA_REAL_BITS
                                    && !v.is_nan()
                                    && t != "\0NA"
                            })
                            .map(|(&v, t)| (v, t.as_str()))
                            .collect();
                        pairs.sort_by(|(a, _), (b, _)| {
                            a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                        });
                        let nan_present = values
                            .iter()
                            .any(|v| v.is_nan() && v.to_bits() != r_core::object::NA_REAL_BITS);
                        let mut seen = std::collections::HashSet::new();
                        let mut derived = Vec::new();
                        for (_, text) in pairs {
                            if seen.insert(text) {
                                derived.push(text.to_string());
                            }
                        }
                        if nan_present && seen.insert("NaN") {
                            derived.push("NaN".to_string());
                        }
                        derived
                    }
                    Some(RObject::Logical(values)) if texts.len() == values.len() => {
                        let mut pairs: Vec<(i32, &str)> = values
                            .iter()
                            .zip(texts.iter())
                            .filter(|&(&v, t)| v != r_core::object::NA_INTEGER && t != "\0NA")
                            .map(|(&v, t)| (v, t.as_str()))
                            .collect();
                        pairs.sort_by_key(|&(v, _)| v);
                        let mut seen = std::collections::HashSet::new();
                        let mut derived = Vec::new();
                        for (_, text) in pairs {
                            if seen.insert(text) {
                                derived.push(text.to_string());
                            }
                        }
                        derived
                    }
                    _ => {
                        let mut ls: Vec<String> =
                            texts.iter().filter(|s| *s != "\0NA").cloned().collect();
                        ls.sort_by(|a, b| gnu_collate_cmp_text(heap, a, b));
                        ls.dedup();
                        ls
                    }
                }
            };
            ls.retain(|s| !exclude_set.contains(s));
            ls.dedup();
            ls
        }
    };
    if na_included && texts.iter().any(|s| s == "\0NA") && !levels.iter().any(|s| s == "\0NA") {
        levels.push("\0NA".to_string());
    }
    // Check explicit levels for duplicates before labels remapping (GNU factor.R).
    for j in 1..levels.len() {
        if levels[..j].contains(&levels[j]) {
            return Err(
                EvalError::Condition(format!("factor level [{}] is duplicated", j + 1)).into(),
            );
        }
    }
    let mut codes: Vec<i32> = texts
        .iter()
        .map(|s| {
            levels
                .iter()
                .position(|l| l == s)
                .map(|p| p as i32 + 1)
                .unwrap_or(r_core::object::NA_INTEGER)
        })
        .collect();
    // GNU's labels rule: one label is a stem suffixed by the
    // level index; otherwise the width must equal the level width. Duplicate
    // labels collapse levels (via levels(f) <- labels in GNU factor.R).
    // Explicit character labels are CHARSXPs. Converting them to display
    // text would lose encoding marks and collapse distinct invalid bytes.
    let labels = if let Some(labels) = labels_arg {
        if labels.len() == levels.len() {
            let mut unique_labels = Vec::with_capacity(labels.len());
            let mut remap: Vec<i32> = Vec::with_capacity(labels.len());
            for label in labels {
                if let Some(pos) = unique_labels
                    .iter()
                    .position(|&u| charsxp_identical(interner, u, label))
                {
                    remap.push(pos as i32 + 1);
                } else {
                    unique_labels.push(label);
                    remap.push(unique_labels.len() as i32);
                }
            }
            for code in &mut codes {
                if *code != r_core::object::NA_INTEGER {
                    *code = remap[(*code - 1) as usize];
                }
            }
            unique_labels
        } else if labels.len() == 1 {
            let stem = interner.string_text(labels[0]).to_owned();
            (1..=levels.len())
                .map(|i| interner.intern_string(&format!("{stem}{i}")))
                .collect()
        } else {
            return Err(EvalError::Condition(format!(
                "invalid 'labels'; length {} should be 1 or {}",
                labels.len(),
                levels.len()
            ))
            .into());
        }
    } else {
        levels
            .iter()
            .map(|label| interner.intern_string(label))
            .collect()
    };
    let names = get_attrib(heap, interner, operands[0], "names");
    finish_factor_with_names(heap, interner, codes, labels, ordered, names)
}

fn finish_factor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    codes: Vec<i32>,
    interned: Vec<r_core::intern::InternedStr>,
    ordered: bool,
) -> EvalResult {
    finish_factor_with_names(heap, interner, codes, interned, ordered, None)
}

fn finish_factor_with_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    codes: Vec<i32>,
    interned: Vec<r_core::intern::InternedStr>,
    ordered: bool,
    names: Option<ValueId>,
) -> EvalResult {
    // GNU's levels validation exactly: factor objects can never carry a
    // duplicated label, the first repeated position naming the error.
    for j in 1..interned.len() {
        if interned[..j].contains(&interned[j]) {
            return Err(
                EvalError::Condition(format!("factor level [{}] is duplicated", j + 1)).into(),
            );
        }
    }
    let mut obj = heap.alloc(RObject::Integer(codes));
    if let Some(names) = names {
        obj = copy_with_attrib(heap, interner, obj, "names", names).map_err(RSignal::from)?;
    }
    let levels_obj = heap.alloc(RObject::String(interned));
    let obj = copy_with_attrib(heap, interner, obj, "levels", levels_obj).map_err(RSignal::from)?;
    let class_names: Vec<r_core::intern::InternedStr> = if ordered {
        vec![
            interner.intern_string("ordered"),
            interner.intern_string("factor"),
        ]
    } else {
        vec![interner.intern_string("factor")]
    };
    let class_obj = heap.alloc(RObject::String(class_names));
    copy_with_attrib(heap, interner, obj, "class", class_obj).map_err(RSignal::from)
}

/// `levels<-` — GNU's full remap discipline. Character vector form maps
/// positionally over the current levels with NA entries dropping levels
/// (elements recode to NA, higher codes shift down); a named list form
/// remaps new-level-names to the old labels they absorb. Length mismatch
/// in the vector form is GNU's "number of levels differs" error. On
/// non-factors the attribute attaches plainly exactly as GNU.
pub fn levels_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "levels<-", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 2)?;
    let object = operands[0];
    let value = operands[1];
    let is_factor = match get_attrib(heap, interner, object, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => {
                values.iter().any(|v| interner.string_text(*v) == "factor")
            }
            _ => false,
        },
        None => false,
    };
    if !is_factor {
        return copy_with_attrib(heap, interner, object, "levels", value).map_err(RSignal::from);
    }
    let old_levels: Vec<String> = match get_attrib(heap, interner, object, "levels") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };
    let codes = match heap.object(object) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => return Err(EvalError::TypeError("levels target must be integer-coded").into()),
    };

    // The list form: names are new levels, elements the old labels each
    // absorbs — a full recode map.
    if let Some(RObject::List(items)) = heap.object(value).cloned() {
        let names_id = get_attrib(heap, interner, value, "names");
        let new_names: Vec<String> = match names_id {
            Some(id) => string_vec(heap, interner, id),
            None => Vec::new(),
        };
        // Map old label -> new code (1-based).
        let mut remap: Vec<(String, usize)> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let absorbed = string_vec(heap, interner, *item);
            for label in absorbed {
                remap.push((label, i + 1));
            }
        }
        let new_codes: Vec<i32> = codes
            .iter()
            .map(|c| {
                if *c == r_core::object::NA_INTEGER {
                    return r_core::object::NA_INTEGER;
                }
                let label = old_levels
                    .get((*c - 1) as usize)
                    .cloned()
                    .unwrap_or_default();
                remap
                    .iter()
                    .find(|(l, _)| *l == label)
                    .map(|(_, nc)| *nc as i32)
                    .unwrap_or(r_core::object::NA_INTEGER)
            })
            .collect();
        return rebuild_factor(heap, interner, object, new_codes, new_names);
    }

    // Vector form: positional rename with NA-drop recoding.
    let new_names_raw = string_vec(heap, interner, value);
    if new_names_raw.len() != old_levels.len() {
        return Err(EvalError::Condition("number of levels differs".to_string()).into());
    }
    // Positional map old position -> new name; NA drops the level.
    // Surviving levels compact in order; codes remap.
    let mut surviving: Vec<String> = Vec::new();
    let mut position_map: Vec<Option<usize>> = Vec::new(); // old idx -> new 0-based
    for name in new_names_raw.iter() {
        if name == "\0NA" || name == "NA" && !old_levels.contains(name) {
            position_map.push(None);
        } else if let Some(existing) = surviving.iter().position(|s| s == name) {
            position_map.push(Some(existing));
        } else {
            position_map.push(Some(surviving.len()));
            surviving.push(name.clone());
        }
    }
    let new_codes: Vec<i32> = codes
        .iter()
        .map(|c| {
            if *c == r_core::object::NA_INTEGER {
                return r_core::object::NA_INTEGER;
            }
            match position_map.get((*c - 1) as usize) {
                Some(Some(new_pos)) => *new_pos as i32 + 1,
                _ => r_core::object::NA_INTEGER,
            }
        })
        .collect();
    rebuild_factor(heap, interner, object, new_codes, surviving)
}

/// Reassemble a factor with recoded integers and fresh levels — the
/// copy-on-write discipline the replacement forms share.
pub fn rebuild_factor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _object: ValueId,
    new_codes: Vec<i32>,
    new_levels: Vec<String>,
) -> EvalResult {
    let interned: Vec<r_core::intern::InternedStr> = new_levels
        .iter()
        .map(|l| interner.intern_string(l))
        .collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    // Fresh integer vector carrying the recoded values; class and levels
    // attach through copy-on-write discipline.
    let fresh = heap.alloc(RObject::Integer(new_codes));
    let fresh =
        copy_with_attrib(heap, interner, fresh, "levels", levels_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
    copy_with_attrib(heap, interner, fresh, "class", class_obj).map_err(RSignal::from)
}

/// relevel(factor, ref) — moves the reference level to the front of the
/// levels vector and recodes the data positions to the new ordering.
pub fn relevel_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    let f = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("relevel requires a factor"))?;
    let refv = positional
        .get(1)
        .copied()
        .ok_or(EvalError::TypeError("relevel requires ref"))?;
    let levels_id = get_attrib(heap, interner, f, "levels")
        .ok_or(EvalError::TypeError("relevel requires a factor"))
        .map_err(RSignal::from)?;
    let levels = string_vec(heap, interner, levels_id);
    let ref_index: usize = match heap.object(refv) {
        Some(RObject::String(_)) => {
            let label = string_operand(heap, interner, refv).unwrap_or_default();
            levels
                .iter()
                .position(|l| *l == label)
                .ok_or(EvalError::TypeError("'ref' must be an existing level"))
                .map_err(RSignal::from)?
        }
        _ => {
            let n = first_real(heap, refv).map_err(RSignal::from)? as usize;
            if n < 1 || n > levels.len() {
                return Err(EvalError::TypeError("'ref' must be an existing level").into());
            }
            n - 1
        }
    };
    // New ordering: ref first, the rest in their original relative order.
    let mut new_order: Vec<usize> = vec![ref_index];
    new_order.extend((0..levels.len()).filter(|i| *i != ref_index));
    // Recode: old code c (1-based into old levels) becomes position in new order.
    let mut recode = vec![0i32; levels.len() + 1];
    for (new_pos, old_idx) in new_order.iter().enumerate() {
        recode[old_idx + 1] = new_pos as i32 + 1;
    }
    let codes = match heap.object(f) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Err(EvalError::TypeError("relevel requires a factor").into()),
    };
    let new_codes: Vec<i32> = codes
        .iter()
        .map(|&c| {
            if c == r_core::object::NA_INTEGER || c < 1 {
                r_core::object::NA_INTEGER
            } else {
                recode[c as usize]
            }
        })
        .collect();
    let new_levels: Vec<String> = new_order.iter().map(|i| levels[*i].clone()).collect();
    let interned: Vec<_> = new_levels
        .iter()
        .map(|l| interner.intern_string(l))
        .collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let mut result = heap.alloc(RObject::Integer(new_codes));
    result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    if let Some(classv) = get_attrib(heap, interner, f, "class") {
        result =
            copy_with_attrib(heap, interner, result, "class", classv).map_err(RSignal::from)?;
    }
    if let Some(names) = get_attrib(heap, interner, f, "names") {
        result = copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)?;
    }
    Ok(result)
}

/// class vector membership — the shared predicate behind is.factor/is.ordered.
pub fn class_contains(heap: &Heap, interner: &SymbolInterner, value: ValueId, class: &str) -> bool {
    match get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) => vals.iter().any(|v| interner.string_text(*v) == class),
            _ => false,
        },
        None => false,
    }
}

/// ordered() — the factor constructor plus the two-element class vector
/// exactly as GNU: c("ordered", "factor").
pub fn ordered_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let factored = factor_primitive(heap, interner, args, caller_env)?;
    let ordered = interner.intern_string("ordered");
    let factor = interner.intern_string("factor");
    let class_obj = heap.alloc(RObject::String(vec![ordered, factor]));
    copy_with_attrib(heap, interner, factored, "class", class_obj).map_err(RSignal::from)
}

/// GNU's re-factorization: the original level order survives but levels
/// absent from the data drop — as.ordered's factor-input semantics.
pub fn refactor_dropping_unused(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    factor: ValueId,
) -> EvalResult {
    let codes: Vec<i32> = match heap.object(factor) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Ok(factor),
    };
    let levels: Vec<String> = match get_attrib(heap, interner, factor, "levels") {
        Some(l) => string_vec(heap, interner, l),
        None => Vec::new(),
    };
    let used: Vec<bool> = {
        let mut u = vec![false; levels.len()];
        for code in &codes {
            if *code != r_core::object::NA_INTEGER && *code >= 1 && (*code as usize) <= levels.len()
            {
                u[(*code as usize) - 1] = true;
            }
        }
        u
    };
    // Remap codes onto the filtered level set exactly as GNU's refactors.
    let mut remap = vec![0i32; levels.len() + 1];
    let mut kept: Vec<String> = Vec::new();
    for (index, level) in levels.iter().enumerate() {
        if used[index] {
            kept.push(level.clone());
            remap[index + 1] = kept.len() as i32;
        }
    }
    let new_codes: Vec<i32> = codes
        .iter()
        .map(|c| {
            if *c == r_core::object::NA_INTEGER {
                *c
            } else {
                remap[*c as usize]
            }
        })
        .collect();
    let result = heap.alloc(RObject::Integer(new_codes));
    let interned: Vec<_> = kept.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

/// The aperm element permutation: out multi-index (i_1..i_n) draws input
/// element j where j_{perm[m]} = i_m — column-major strides throughout.
pub fn aperm_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    dims: &[usize],
    perm: &[usize],
    resize: bool,
) -> EvalResult {
    let n = dims.len();
    if n == 0 || perm.len() != n {
        return Err(EvalError::TypeError("aperm dimension mismatch").into());
    }
    let out_dims: Vec<usize> = perm.iter().map(|p| dims[p - 1]).collect();
    // Walk in output order. Each axis advances by its original
    // column-major stride and wraps independently, so no per-element
    // coordinate vectors or full-size index map are needed.
    let mut total = 1usize;
    let mut strides = Vec::with_capacity(n);
    for &extent in dims {
        strides.push(total);
        total = total
            .checked_mul(extent)
            .ok_or(EvalError::TypeError("aperm dimension overflow"))?;
    }
    let mut axes: Vec<_> = perm
        .iter()
        .map(|&axis| (0usize, dims[axis - 1], strides[axis - 1]))
        .collect();
    let mut offset = 0usize;
    let indices = (0..total).map(|_| {
        let here = offset;
        for (coord, extent, stride) in &mut axes {
            if *coord + 1 < *extent {
                *coord += 1;
                offset += *stride;
                break;
            }
            offset -= *coord * *stride;
            *coord = 0;
        }
        here
    });
    // A cyclic permutation swaps two groups of contiguous axes. Treat
    // each group as one dimension and transpose the resulting matrix.
    let split = perm[0] - 1;
    let rotation = perm.iter().copied().eq((split + 1..=n).chain(1..=split));
    macro_rules! permute {
        ($v:expr, $variant:ident) => {{
            let out = if $v.len() == total && perm.iter().copied().eq(1..=n) {
                $v.clone()
            } else if $v.len() == total && rotation && total > 0 {
                let rows = strides[split];
                let mut transposed = Vec::with_capacity(total);
                for row in 0..rows {
                    transposed.extend($v[row..].iter().step_by(rows).copied());
                }
                transposed
            } else {
                indices.filter_map(|i| $v.get(i).copied()).collect()
            };
            heap.alloc(RObject::$variant(out))
        }};
    }
    let result = match heap.object(value) {
        Some(RObject::Integer(v)) => permute!(v, Integer),
        Some(RObject::Real(v)) => permute!(v, Real),
        Some(RObject::Logical(v)) => permute!(v, Logical),
        Some(RObject::String(v)) => permute!(v, String),
        Some(RObject::Complex(v)) => permute!(v, Complex),
        Some(RObject::Raw(v)) => permute!(v, Raw),
        Some(RObject::List(v)) => permute!(v, List),
        _ => return Err(EvalError::TypeError("aperm requires a vector").into()),
    };
    // The output is freshly allocated. Attach dimensions without copying
    // the entire permuted payload a second time.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(result);
    if !resize {
        // GNU attaches the original dimension object unchanged when
        // resize=FALSE; dimnames and every other attribute stay behind.
        if let Some(dim_id) = get_attrib(heap, interner, value, "dim") {
            arithmetic::install_attribute_in_place(heap, interner, result, "dim", dim_id);
        }
        return Ok(result);
    }
    let mut dim_obj = heap.alloc(RObject::Integer(
        out_dims.iter().map(|d| *d as i32).collect(),
    ));
    // names(dim(a)) permute together with the dimensions, matching GNU's
    // dimsr names handling.
    if let Some(old_dim) = get_attrib(heap, interner, value, "dim")
        && let Some(old_names) = get_attrib(heap, interner, old_dim, "names")
        && let Some(RObject::String(names)) = heap.object(old_names).cloned()
    {
        let permuted: Vec<_> = perm
            .iter()
            .map(|p| {
                names
                    .get(*p - 1)
                    .copied()
                    .unwrap_or_else(|| interner.intern_string(""))
            })
            .collect();
        let names_obj = heap.alloc(RObject::String(permuted));
        dim_obj =
            copy_with_attrib(heap, interner, dim_obj, "names", names_obj).map_err(RSignal::from)?;
    }
    arithmetic::install_attribute_in_place(heap, interner, result, "dim", dim_obj);
    // dimnames permute elementwise; names(dimnames(a)) permute in the
    // same coordinate system exactly as GNU.
    if let Some(old_dn) = get_attrib(heap, interner, value, "dimnames")
        && let Some(RObject::List(items)) = heap.object(old_dn).cloned()
    {
        let permuted_items: Vec<ValueId> = perm
            .iter()
            .map(|p| items.get(*p - 1).copied().unwrap_or(ValueId::NIL))
            .collect();
        let mut dn_obj = heap.alloc(RObject::List(permuted_items));
        if let Some(old_dn_names) = get_attrib(heap, interner, old_dn, "names")
            && let Some(RObject::String(names)) = heap.object(old_dn_names).cloned()
        {
            let permuted: Vec<_> = perm
                .iter()
                .map(|p| {
                    names
                        .get(*p - 1)
                        .copied()
                        .unwrap_or_else(|| interner.intern_string(""))
                })
                .collect();
            let names_obj = heap.alloc(RObject::String(permuted));
            dn_obj = copy_with_attrib(heap, interner, dn_obj, "names", names_obj)
                .map_err(RSignal::from)?;
        }
        arithmetic::install_attribute_in_place(heap, interner, result, "dimnames", dn_obj);
    }
    Ok(result)
}

pub(super) fn addna_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // NA becomes a trailing level exactly as GNU — missing codes
    // recode to the new level index so is.na reports FALSE for
    // them; ifany guards the addition on actual missingness.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let factored = if is_factor(heap, interner, operands[0]) {
        operands[0]
    } else {
        factor_primitive(heap, interner, args, caller_env)?
    };
    let mut ifany = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        if tag_name == "ifany" {
            let v = eval(heap, interner, car, caller_env)?;
            ifany = logical_scalar(heap, v);
        }
        cursor = next;
    }
    let mut codes: Vec<i32> = match heap.object(factored) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Err(EvalError::TypeError("addNA requires a factor").into()),
    };
    let has_na = codes.contains(&r_core::object::NA_INTEGER);
    let already = match get_attrib(heap, interner, factored, "levels") {
        Some(l) => string_vec(heap, interner, l).iter().any(|s| s == "\0NA"),
        None => false,
    };
    if already || (ifany && !has_na) {
        return Ok(factored);
    }
    let mut levels: Vec<String> = match get_attrib(heap, interner, factored, "levels") {
        Some(l) => string_vec(heap, interner, l),
        None => Vec::new(),
    };
    levels.push("\0NA".to_string());
    let na_index = levels.len() as i32;
    for code in codes.iter_mut() {
        if *code == r_core::object::NA_INTEGER {
            *code = na_index;
        }
    }
    let result = heap.alloc(RObject::Integer(codes));
    let interned: Vec<_> = levels.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn interaction_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU interaction(): variadic factors combine with the first
    // factor varying fastest unless lex.order requests lexical
    // factor-major ordering. A lone list argument expands as the
    // factor list, matching the R-level wrapper.
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut drop = false;
    let mut lex_order = false;
    let mut sep = ".".to_string();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        match tag_name.as_str() {
            "drop" => drop = logical_scalar(heap, value),
            "sep" => sep = string_operand(heap, interner, value).unwrap_or_else(|| ".".to_string()),
            "lex.order" => lex_order = logical_scalar(heap, value),
            "" => inputs.push(value),
            _ => inputs.push(value),
        }
        cursor = cdr;
    }
    if inputs.len() == 1 && matches!(heap.object(inputs[0]), Some(RObject::List(_))) {
        inputs = match heap.object(inputs[0]) {
            Some(RObject::List(items)) => items.clone(),
            _ => inputs,
        };
    }
    if inputs.is_empty() {
        return Err(EvalError::Condition("No factors specified".to_string()).into());
    }
    let mut factor_codes: Vec<Vec<i32>> = Vec::new();
    let mut factor_levels: Vec<Vec<String>> = Vec::new();
    for input in inputs {
        let factored = if is_factor(heap, interner, input) {
            if drop {
                refactor_dropping_unused(heap, interner, input)?
            } else {
                input
            }
        } else {
            let fargs = heap.alloc(RObject::Pairlist {
                car: input,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            factor_primitive(heap, interner, fargs, caller_env)?
        };
        let codes: Vec<i32> = match heap.object(factored) {
            Some(RObject::Integer(v)) => v.clone(),
            _ => Vec::new(),
        };
        let levels: Vec<String> = match get_attrib(heap, interner, factored, "levels") {
            Some(l) => string_vec(heap, interner, l),
            None => Vec::new(),
        };
        factor_codes.push(codes);
        factor_levels.push(levels);
    }
    let n = factor_codes.iter().map(Vec::len).max().unwrap_or(0);
    let mut strides = vec![1usize; factor_levels.len()];
    if lex_order {
        // Lexical order makes the first factor outermost, so the
        // last factor carries unit stride.
        for i in (0..factor_levels.len().saturating_sub(1)).rev() {
            strides[i] = strides[i + 1] * factor_levels[i + 1].len().max(1);
        }
    } else {
        for i in 1..factor_levels.len() {
            strides[i] = strides[i - 1] * factor_levels[i - 1].len().max(1);
        }
    }
    let total: usize = factor_levels.iter().map(|l| l.len().max(1)).product();
    let mut all_levels: Vec<String> = Vec::new();
    let mut all_tuples: Vec<Vec<usize>> = Vec::new();
    for flat in 0..total {
        let mut tuple = Vec::new();
        let mut pieces = Vec::new();
        let mut empty = false;
        for i in 0..factor_levels.len() {
            if factor_levels[i].is_empty() {
                empty = true;
                break;
            }
            let idx = (flat / strides[i]) % factor_levels[i].len();
            tuple.push(idx);
            pieces.push(factor_levels[i][idx].clone());
        }
        if empty {
            break;
        }
        all_tuples.push(tuple);
        all_levels.push(pieces.join(&sep));
    }
    let mut observed = vec![false; all_levels.len()];
    let mut row_codes: Vec<i32> = Vec::new();
    for row in 0..n {
        let mut tuple = Vec::new();
        let mut missing = false;
        for codes in &factor_codes {
            let len = codes.len();
            if len == 0 {
                missing = true;
                break;
            }
            let code = codes[row % len];
            if code == r_core::object::NA_INTEGER || code < 1 {
                missing = true;
                break;
            }
            tuple.push((code - 1) as usize);
        }
        if missing {
            row_codes.push(r_core::object::NA_INTEGER);
            continue;
        }
        match all_tuples.iter().position(|t| *t == tuple) {
            Some(pos) => {
                observed[pos] = true;
                row_codes.push((pos + 1) as i32);
            }
            None => row_codes.push(r_core::object::NA_INTEGER),
        }
    }
    let levels: Vec<String> = if drop {
        let remap: Vec<usize> = (0..all_levels.len()).filter(|&i| observed[i]).collect();
        let mut remap_codes = vec![0i32; all_levels.len() + 1];
        for (newpos, oldpos) in remap.iter().enumerate() {
            remap_codes[*oldpos + 1] = (newpos + 1) as i32;
        }
        for code in row_codes.iter_mut() {
            if *code != r_core::object::NA_INTEGER {
                *code = remap_codes[*code as usize];
            }
        }
        remap.iter().map(|&i| all_levels[i].clone()).collect()
    } else {
        all_levels
    };
    let result = heap.alloc(RObject::Integer(row_codes));
    let interned: Vec<_> = levels.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn cut_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(result) = try_method_dispatch(heap, interner, "cut", args, caller_env)? {
        return Ok(result);
    }
    // Interval binning exactly as GNU: right=TRUE intervals open
    // left, include.lowest closing the first left endpoint;
    // right=FALSE mirrors with include.lowest closing the last
    // right endpoint. NA and out-of-range stay missing.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let xs = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let mut breaks = reals_of_value(heap, operands[1]).map_err(RSignal::from)?;
    breaks.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut include_lowest = false;
    let mut right = true;
    let mut labels_arg: Option<ValueId> = None;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            match tname.as_str() {
                "include.lowest" => include_lowest = logical_scalar(heap, v),
                "right" => right = logical_scalar(heap, v),
                "labels" => labels_arg = Some(v),
                _ => {}
            }
        }
        cursor = next;
    }
    let nbreaks = breaks.len();
    if nbreaks < 2 {
        return Err(EvalError::TypeError("cut requires at least two breaks").into());
    }
    let nintervals = nbreaks - 1;
    let fmt_break = |v: f64| -> String {
        if v.fract() == 0.0 && v.abs() < 1e15 {
            format!("{}", v as i64)
        } else {
            r_core::print::format_real(v)
        }
    };
    let default_labels: Vec<String> = (0..nintervals)
        .map(|i| {
            let lo = fmt_break(breaks[i]);
            let hi = fmt_break(breaks[i + 1]);
            if right {
                let open = if i == 0 && include_lowest { "[" } else { "(" };
                format!("{open}{lo},{hi}]")
            } else {
                let close = if i == nintervals - 1 && include_lowest {
                    "]"
                } else {
                    ")"
                };
                format!("[{lo},{hi}{close}")
            }
        })
        .collect();
    let labels_false = matches!(labels_arg, Some(v) if matches!(heap.object(v), Some(RObject::Logical(l)) if l.first().copied().unwrap_or(1) == 0));
    let custom_labels: Option<Vec<String>> = match labels_arg {
        Some(v) if !labels_false => {
            let texts = string_vec(heap, interner, v);
            if texts.is_empty() { None } else { Some(texts) }
        }
        _ => None,
    };
    let labels: Vec<String> = custom_labels
        .clone()
        .unwrap_or_else(|| default_labels.clone());
    // Binning: each x locates its interval exactly as GNU's
    // boundary scan.
    let codes: Vec<i32> = xs
        .iter()
        .map(|x| {
            if x.is_nan() {
                return r_core::object::NA_INTEGER;
            }
            let x = *x;
            for i in 0..nintervals {
                let lo = breaks[i];
                let hi = breaks[i + 1];
                let inside = if right {
                    let lo_ok = if i == 0 && include_lowest {
                        x >= lo
                    } else {
                        x > lo
                    };
                    lo_ok && x <= hi
                } else {
                    let hi_ok = if i == nintervals - 1 && include_lowest {
                        x <= hi
                    } else {
                        x < hi
                    };
                    x >= lo && hi_ok
                };
                if inside {
                    return (i + 1) as i32;
                }
            }
            r_core::object::NA_INTEGER
        })
        .collect();
    if labels_false {
        return Ok(heap.alloc(RObject::Integer(codes)));
    }
    let result = heap.alloc(RObject::Integer(codes));
    let interned: Vec<_> = labels.iter().map(|s| interner.intern_string(s)).collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}
