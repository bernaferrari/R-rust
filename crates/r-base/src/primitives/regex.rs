use super::*;

/// `grep(pattern, x, value)` / `grepl(pattern, x)` — elementwise leftmost
/// search through the pure-Rust regex engine. grepl returns the logical
/// mask exactly as GNU; grep returns indices by default or the matching
/// values with value=TRUE.
/// The regex workspace guard exactly as the session memory discipline
/// arranges: a backtracking compile of a pathological pattern materializes
/// node trees and capture frames proportional to the pattern length, so a
/// pattern whose workspace estimate exceeds the session budget is refused
/// before compilation begins. The threshold sits far above every legitimate
/// use while keeping the wasm stack and heap safe.
pub fn regex_workspace_guard(pattern: &str) -> Result<(), RSignal> {
    const WORKSPACE_BYTES_PER_CHAR: usize = 32;
    const SESSION_WORKSPACE_BUDGET: usize = 4 * 1024 * 1024;
    if pattern
        .chars()
        .count()
        .saturating_mul(WORKSPACE_BYTES_PER_CHAR)
        > SESSION_WORKSPACE_BUDGET
    {
        return Err(RSignal::Error(EvalError::Condition(
            "regex workspace exceeds session memory limit".to_string(),
        )));
    }
    Ok(())
}

/// Read the scalar pattern/replacement control exactly as grep.c does:
/// a character vector of length zero is invalid, length greater than one
/// warns and uses the first element, and the NA sentinel remains visible
/// so the regex family can apply GNU's per-operation missing lattice.
fn regex_scalar_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    label: &str,
    caller_env: ValueId,
) -> Result<String, RSignal> {
    let vals = match heap.object(value) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => Vec::new(),
    };
    if vals.is_empty() {
        return Err(EvalError::Condition(format!("invalid '{label}' argument")).into());
    }
    if vals.len() > 1 {
        signal_warning(
            heap,
            interner,
            &format!("argument '{label}' has length > 1 and only the first element will be used"),
            caller_env,
        )?;
    }
    Ok(interner.string_text(vals[0]).to_string())
}

/// grep/grepl internal — positional exactly as GNU:
/// (pattern, x, ignore.case, value, perl, fixed, useBytes, invert).
pub fn grep_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    logical: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 8)?;
    let pattern_raw = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    let x_arg = operands[1];
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let value_mode = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let _use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let invert = gnu_boolean_scalar(heap, interner, operands[7]).map_err(RSignal::from)?;
    let texts = string_vec(heap, interner, x_arg);

    // GNU's NA-pattern lattice: grep/grepl answer one missing value per
    // input element regardless of mode; value=TRUE is a character missing
    // vector rather than a selection.
    if pattern_raw == "\0NA" {
        if logical {
            return Ok(heap.alloc(RObject::Logical(vec![
                r_core::object::NA_INTEGER;
                texts.len()
            ])));
        }
        if value_mode {
            let sentinel = interner.intern_string("\0NA");
            return Ok(heap.alloc(RObject::String(vec![sentinel; texts.len()])));
        }
        return Ok(heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER;
            texts.len()
        ])));
    }

    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw
    };
    if !fixed && !perl {
        regex_workspace_guard(&pattern)?;
    }
    let matches: Vec<bool> = texts
        .iter()
        .map(|text| {
            // NA strings are simply non-matching — invert then selects
            // them exactly as any other non-match.
            if text == "\0NA" {
                invert
            } else {
                let haystack = if ignore_case {
                    text.to_lowercase()
                } else {
                    text.clone()
                };
                let found = if fixed {
                    haystack.contains(&pattern)
                } else if perl {
                    fancy_regex::Regex::new(&pattern)
                        .ok()
                        .and_then(|re| re.find(&haystack).ok().flatten())
                        .is_some()
                } else {
                    let primary = r_core::regex::regex_search(&pattern, &haystack).is_some();
                    if primary {
                        true
                    } else {
                        let expanded = r_core::regex::expand_posix_classes(&pattern);
                        fancy_regex::Regex::new(&expanded)
                            .ok()
                            .and_then(|re| re.find(&haystack).ok().flatten())
                            .is_some()
                    }
                };
                found != invert
            }
        })
        .collect();
    if logical {
        let out: Vec<i32> = matches.iter().map(|m| if *m { 1 } else { 0 }).collect();
        return Ok(heap.alloc(RObject::Logical(out)));
    }
    let selected: Vec<usize> = matches
        .iter()
        .enumerate()
        .filter_map(|(i, matched)| if *matched { Some(i) } else { None })
        .collect();
    if value_mode {
        let out: Vec<r_core::intern::InternedStr> = selected
            .iter()
            .map(|i| interner.intern_string(&texts[*i]))
            .collect();
        let mut result = heap.alloc(RObject::String(out));
        // value=TRUE preserves the selected input names exactly as GNU.
        if let Some(names_id) = get_attrib(heap, interner, x_arg, "names") {
            let input_names = string_vec(heap, interner, names_id);
            if !input_names.is_empty() {
                let selected_names: Vec<r_core::intern::InternedStr> = selected
                    .iter()
                    .map(|i| {
                        interner
                            .intern_string(input_names.get(*i).map(String::as_str).unwrap_or(""))
                    })
                    .collect();
                let names_obj = heap.alloc(RObject::String(selected_names));
                result = copy_with_attrib(heap, interner, result, "names", names_obj)
                    .map_err(RSignal::from)?;
            }
        }
        return Ok(result);
    }
    let out: Vec<i32> = selected.iter().map(|i| *i as i32 + 1).collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

type CaptureSpans = Vec<Option<(usize, usize)>>;

type RegexMatchSpans = (usize, usize, CaptureSpans);

/// `regexpr(pattern, x)` — match positions and lengths exactly as GNU:
/// 1-based start positions with -1 for no match, carrying the match.length
/// attribute.
pub fn regexpr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 6)?;
    let pattern_raw = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    if pattern_raw == "\0NA" {
        return Err(EvalError::Condition("invalid 'pattern' argument".to_string()).into());
    }
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let use_bytes_flag = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw
    };
    let texts: Vec<String> = string_vec(heap, interner, operands[1])
        .iter()
        .map(|text| {
            if ignore_case && *text != "\0NA" {
                text.to_lowercase()
            } else {
                text.clone()
            }
        })
        .collect();
    // fancy-regex compiles the perl dialect exactly as PCRE arranges —
    // named groups extracting in order, escapes carrying through.
    let compiled = if perl && !fixed {
        fancy_regex::Regex::new(&pattern).ok()
    } else {
        None
    };
    let group_names: Vec<String> = compiled
        .as_ref()
        .map(|re| {
            re.capture_names()
                .skip(1)
                .map(|n| n.unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default();
    let group_count = compiled
        .as_ref()
        .map(|re| re.captures_len().saturating_sub(1))
        .unwrap_or(0);
    let mut positions: Vec<i32> = Vec::new();
    let mut lengths: Vec<i32> = Vec::new();
    // The capture matrices fill column-major exactly as GNU's matrix
    // layout — group one's rows then group two's — non-participating
    // groups answering zero, no-match rows negative one, NA rows NA
    // exactly as PR#16484's initialization discipline.
    let mut cap_start: Vec<i32> = vec![0; texts.len() * group_count];
    let mut cap_len: Vec<i32> = vec![0; texts.len() * group_count];
    for (row, text) in texts.iter().enumerate() {
        if text == "\0NA" {
            positions.push(r_core::object::NA_INTEGER);
            lengths.push(r_core::object::NA_INTEGER);
            for g in 0..group_count {
                cap_start[g * texts.len() + row] = r_core::object::NA_INTEGER;
                cap_len[g * texts.len() + row] = r_core::object::NA_INTEGER;
            }
            continue;
        }
        // Canonicalize matcher spans in character coordinates before the
        // output-coordinate conversion. Rust regex matches report byte
        // offsets while the local POSIX matcher already reports character
        // offsets; GNU's useBytes lattice applies only after that input
        // coordinate distinction is removed.
        let byte_pos_to_char = |bpos: usize| -> usize {
            text.char_indices()
                .position(|(idx, _)| idx >= bpos)
                .unwrap_or_else(|| text.chars().count())
        };
        let found: Option<RegexMatchSpans> = if fixed {
            text.find(&pattern).map(|pos| {
                let end = pos + pattern.len();
                (byte_pos_to_char(pos), byte_pos_to_char(end), Vec::new())
            })
        } else if let Some(re) = &compiled {
            re.captures(text).ok().flatten().map(|caps| {
                let whole = caps
                    .get(0)
                    .map(|m| (byte_pos_to_char(m.start()), byte_pos_to_char(m.end())))
                    .unwrap_or((0, 0));
                let groups: Vec<Option<(usize, usize)>> = (1..=group_count)
                    .map(|g| {
                        caps.get(g)
                            .map(|m| (byte_pos_to_char(m.start()), byte_pos_to_char(m.end())))
                    })
                    .collect();
                (whole.0, whole.1, groups)
            })
        } else {
            regex_workspace_guard(pattern.as_ref())?;
            r_core::regex::regex_search(&pattern, text).map(|(st, en)| (st, en, Vec::new()))
        };
        match found {
            Some((start, end, groups)) => {
                // GNU's useBytes arrangement exactly — positions answer in
                // the byte coordinate system, converting whole and capture
                // spans alike from the canonical character coordinates.
                let mut char_offsets: Vec<usize> = vec![0usize];
                for ch in text.chars() {
                    char_offsets.push(char_offsets.last().unwrap() + ch.len_utf8());
                }
                let byte_at = |pos: usize| -> usize {
                    char_offsets
                        .get(pos)
                        .copied()
                        .unwrap_or_else(|| *char_offsets.last().unwrap_or(&0))
                };
                if use_bytes_flag {
                    let bs = byte_at(start);
                    let be = byte_at(end);
                    positions.push(bs as i32 + 1);
                    lengths.push((be - bs) as i32);
                } else {
                    positions.push(start as i32 + 1);
                    lengths.push((end - start) as i32);
                }
                for (g, range) in groups.iter().enumerate() {
                    match range {
                        Some((gs, ge)) => {
                            let (out_start, out_end) = if use_bytes_flag {
                                (byte_at(*gs), byte_at(*ge))
                            } else {
                                (*gs, *ge)
                            };
                            cap_start[g * texts.len() + row] = (out_start + 1) as i32;
                            cap_len[g * texts.len() + row] =
                                out_end.saturating_sub(out_start) as i32;
                        }
                        None => {
                            cap_start[g * texts.len() + row] = 0;
                            cap_len[g * texts.len() + row] = 0;
                        }
                    }
                }
            }
            None => {
                positions.push(-1);
                lengths.push(-1);
                for g in 0..group_count {
                    cap_start[g * texts.len() + row] = -1;
                    cap_len[g * texts.len() + row] = -1;
                }
            }
        }
    }
    // copy_with_attrib appends, so the application order is GNU's printed
    // order exactly — match.length first, then index.type, then useBytes.
    let result = heap.alloc(RObject::Integer(positions));
    let length_obj = heap.alloc(RObject::Integer(lengths));
    let mut result = copy_with_attrib(heap, interner, result, "match.length", length_obj)
        .map_err(RSignal::from)?;
    // GNU's reporting lattice exactly as grep.c arranges — index.type
    // and useBytes attach only when the byte arrangement engaged through
    // the explicit flag or the all-ASCII optimization, plain multibyte
    // matching carrying neither.
    let all_ascii = pattern.is_ascii() && texts.iter().all(|t| t.is_ascii());
    if use_bytes_flag || all_ascii {
        let label = if use_bytes_flag { "bytes" } else { "chars" };
        let index_type = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
        result = copy_with_attrib(heap, interner, result, "index.type", index_type)
            .map_err(RSignal::from)?;
        let use_bytes = heap.alloc(RObject::Logical(vec![1]));
        result = copy_with_attrib(heap, interner, result, "useBytes", use_bytes)
            .map_err(RSignal::from)?;
    }
    // The capture attributes attach only under the perl engine exactly
    // as grep.c — TRE and fixed never carry them.
    if perl && !fixed && group_count > 0 {
        let n = texts.len() as i32;
        let g = group_count as i32;
        let mut cs = heap.alloc(RObject::Integer(cap_start));
        let dim = heap.alloc(RObject::Integer(vec![n, g]));
        cs = copy_with_attrib(heap, interner, cs, "dim", dim).map_err(RSignal::from)?;
        // dimnames: rows NULL, columns the capture names — unnamed groups
        // carrying empty strings exactly as GNU's matrix labeling.
        let names_interned: Vec<r_core::intern::InternedStr> = group_names
            .iter()
            .map(|n| interner.intern_string(n))
            .collect();
        let names_vec = heap.alloc(RObject::String(names_interned));
        let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, names_vec]));
        cs = copy_with_attrib(heap, interner, cs, "dimnames", dimnames).map_err(RSignal::from)?;
        let result =
            copy_with_attrib(heap, interner, result, "capture.start", cs).map_err(RSignal::from)?;
        let mut cl = heap.alloc(RObject::Integer(cap_len));
        let dim2 = heap.alloc(RObject::Integer(vec![n, g]));
        cl = copy_with_attrib(heap, interner, cl, "dim", dim2).map_err(RSignal::from)?;
        let dimnames2 = heap.alloc(RObject::List(vec![ValueId::NIL, names_vec]));
        cl = copy_with_attrib(heap, interner, cl, "dimnames", dimnames2).map_err(RSignal::from)?;
        let result = copy_with_attrib(heap, interner, result, "capture.length", cl)
            .map_err(RSignal::from)?;
        let cn = heap.alloc(RObject::String(
            group_names
                .iter()
                .map(|n| interner.intern_string(n))
                .collect(),
        ));
        return copy_with_attrib(heap, interner, result, "capture.names", cn)
            .map_err(RSignal::from);
    }
    Ok(result)
}

/// pcre_config — the fixed capability quadruple. The new world's regex
/// engine is Unicode-correct throughout, JIT-less, and stack-safe.
pub fn pcre_config_primitive(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let vals = heap.alloc(RObject::Logical(vec![1, 1, 1, 1]));
    let names: Vec<_> = ["UTF-8", "Unicode properties", "JIT", "stack"]
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, vals, "names", names_obj).map_err(RSignal::from)
}

/// regexec(pattern, text) — the list form of regexpr: one integer vector
/// per text element, each carrying match.length/index.type/useBytes
/// attributes exactly as GNU.
pub fn regexec_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 5)?;
    let pattern_raw = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    if pattern_raw == "\0NA" {
        return Err(EvalError::Condition("invalid 'pattern' argument".to_string()).into());
    }
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let use_bytes_flag0 = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let perl_flag = false;
    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw
    };
    let texts: Vec<String> = string_vec(heap, interner, operands[1])
        .iter()
        .map(|text| {
            if ignore_case && *text != "\0NA" {
                text.to_lowercase()
            } else {
                text.clone()
            }
        })
        .collect();
    // GNU's internal arrangement exactly — byte matching engages whenever
    // the flag sets or every input is pure ASCII, the attribute reporting
    // the effective arrangement rather than the flag.
    let all_ascii = pattern.is_ascii() && texts.iter().all(|t| t.is_ascii());
    let use_bytes_flag = use_bytes_flag0 || all_ascii;
    let escaped_pattern = if fixed {
        pattern
            .chars()
            .flat_map(|ch| {
                if "\\.+*?()|[]{}^$#&-~".contains(ch) {
                    vec!['\\', ch]
                } else {
                    vec![ch]
                }
            })
            .collect::<String>()
    } else {
        pattern.clone()
    };
    let compiled = fancy_regex::Regex::new(&escaped_pattern).ok();
    let mut entries: Vec<ValueId> = Vec::new();
    for text in &texts {
        if text == "\0NA" {
            let entry = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
            let length_obj = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
            let entry = copy_with_attrib(heap, interner, entry, "match.length", length_obj)
                .map_err(RSignal::from)?;
            entries.push(entry);
            continue;
        }
        // GNU's arrangement exactly — capture groups riding the whole
        // match through capture.start and capture.length, positions
        // answering in the coordinate system useBytes selects.
        // fancy-regex positions are byte offsets; the char conversion
        // walks the prefix table element by element.
        let chars: Vec<char> = text.chars().collect();
        let mut byte_prefix: Vec<usize> = vec![0usize];
        for ch in &chars {
            byte_prefix.push(byte_prefix.last().unwrap() + ch.len_utf8());
        }
        // char index for a byte offset — the inverse direction.
        let byte_to_char = |boff: usize| -> usize {
            byte_prefix
                .iter()
                .position(|b| *b >= boff)
                .unwrap_or(chars.len())
        };
        let caps = compiled
            .as_ref()
            .and_then(|re| re.captures(text).ok().flatten());
        let group_count = caps
            .as_ref()
            .map(|c| c.len().saturating_sub(1))
            .unwrap_or(0);
        let convert = |byte_start: usize, byte_end: usize| -> (i32, i32) {
            if use_bytes_flag {
                (byte_start as i32 + 1, (byte_end - byte_start) as i32)
            } else {
                let cs = byte_to_char(byte_start);
                let ce = byte_to_char(byte_end);
                (cs as i32 + 1, (ce - cs) as i32)
            }
        };
        let (pos, len, mut cap_starts, mut cap_lens) = match &caps {
            Some(caps) => {
                let whole = caps.get(0).map(|m| (m.start(), m.end())).unwrap_or((0, 0));
                let (pos, len) = convert(whole.0, whole.1);
                let mut cs: Vec<i32> = Vec::new();
                let mut cl: Vec<i32> = Vec::new();
                for g in 1..=group_count {
                    match caps.get(g) {
                        Some(m) => {
                            let (gp, gl) = convert(m.start(), m.end());
                            cs.push(gp);
                            cl.push(gl);
                        }
                        None => {
                            // GNU's unmatched-group arrangement exactly —
                            // zero position and length rather than NA, the
                            // extraction answering the empty string.
                            cs.push(0);
                            cl.push(0);
                        }
                    }
                }
                (pos, len, cs, cl)
            }
            None => (-1, -1, Vec::new(), Vec::new()),
        };
        let _ = (&mut cap_starts, &mut cap_lens);
        // GNU's vector lattice exactly — the capture positions riding the
        // whole-match position inside the result vector itself exactly as
        // regexec arranges, lengths parallel exactly as the arrangement.
        let mut position_vec = vec![pos];
        position_vec.extend(cap_starts.iter().copied());
        let mut length_vec = vec![len];
        length_vec.extend(cap_lens.iter().copied());
        let entry = heap.alloc(RObject::Integer(position_vec));
        let length_obj = heap.alloc(RObject::Integer(length_vec));
        let entry = copy_with_attrib(heap, interner, entry, "match.length", length_obj)
            .map_err(RSignal::from)?;
        // GNU's reporting lattice exactly — the byte arrangement reports
        // only when the explicit flag engaged it or the all-ASCII
        // optimization applied, the attribute ordering perl-dependent
        // exactly as do_regexec arranges.
        let report_bytes = use_bytes_flag0 || all_ascii;
        let mut entry = entry;
        if report_bytes {
            let use_bytes = heap.alloc(RObject::Logical(vec![1]));
            let label = if use_bytes_flag0 { "bytes" } else { "chars" };
            let index_type = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
            entry = if perl_flag {
                let entry = copy_with_attrib(heap, interner, entry, "useBytes", use_bytes)
                    .map_err(RSignal::from)?;
                copy_with_attrib(heap, interner, entry, "index.type", index_type)
                    .map_err(RSignal::from)?
            } else {
                let entry = copy_with_attrib(heap, interner, entry, "index.type", index_type)
                    .map_err(RSignal::from)?;
                copy_with_attrib(heap, interner, entry, "useBytes", use_bytes)
                    .map_err(RSignal::from)?
            };
        }
        if group_count > 0 {
            // GNU's arrangement exactly — the position vector carries the
            // capture names directly, an empty string leading for the
            // whole match and unnamed groups blank, the attribute only
            // attaching when any group is named.
            if let Some(re) = &compiled {
                let mut names: Vec<String> = vec![String::new()];
                names.extend(
                    re.capture_names()
                        .skip(1)
                        .map(|n| n.unwrap_or("").to_string()),
                );
                if names.iter().any(|n| !n.is_empty()) {
                    let name_obj = heap.alloc(RObject::String(
                        names.iter().map(|n| interner.intern_string(n)).collect(),
                    ));
                    entry = copy_with_attrib(heap, interner, entry, "names", name_obj)
                        .map_err(RSignal::from)?;
                }
            }
        }
        entries.push(entry);
    }
    Ok(heap.alloc(RObject::List(entries)))
}

/// `gregexpr(pattern, text)` — every match position per input element as a
/// list of integer vectors, each carrying match.length, index.type, and
/// useBytes attributes exactly as GNU; no-match elements yield -1/-1.
pub fn gregexpr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 6)?;
    let pattern_raw = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    if pattern_raw == "\0NA" {
        return Err(EvalError::Condition("invalid 'pattern' argument".to_string()).into());
    }
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let use_bytes_flag = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw
    };
    let texts: Vec<String> = match heap.object(operands[1]) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| {
                let text = interner.string_text(*v);
                if ignore_case && text != "\0NA" {
                    text.to_lowercase()
                } else {
                    text.to_string()
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut elements = Vec::new();
    for text in &texts {
        if text == "\0NA" {
            let result = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
            let ml = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
            let result = copy_with_attrib(heap, interner, result, "match.length", ml)
                .map_err(RSignal::from)?;
            elements.push(result);
            continue;
        }
        // GNU's useBytes arrangement exactly — the iteration walks
        // character space consistently, positions converting to the byte
        // coordinate system when useBytes selects it.
        let chars: Vec<char> = text.chars().collect();
        let mut byte_prefix: Vec<usize> = vec![0usize];
        for ch in &chars {
            byte_prefix.push(byte_prefix.last().unwrap() + ch.len_utf8());
        }
        let mut positions: Vec<i32> = Vec::new();
        let mut lengths: Vec<i32> = Vec::new();
        let mut coffset = 0usize;
        for _ in 0..100_000 {
            if coffset > chars.len() {
                break;
            }
            let hay: String = chars[coffset..].iter().collect();
            let found = if fixed {
                let pat_chars: Vec<char> = pattern.chars().collect();
                if pat_chars.is_empty() && coffset >= chars.len() {
                    None
                } else if pat_chars.is_empty() {
                    Some((0, 0))
                } else {
                    let hay_chars: Vec<char> = hay.chars().collect();
                    hay_chars
                        .windows(pat_chars.len())
                        .position(|w| w == pat_chars.as_slice())
                        .map(|pos| (pos, pos + pat_chars.len()))
                }
            } else if perl {
                fancy_regex::Regex::new(&pattern).ok().and_then(|re| {
                    re.find(&hay).ok().flatten().map(|m| {
                        let byte_to_char = |offset: usize| hay[..offset].chars().count();
                        (byte_to_char(m.start()), byte_to_char(m.end()))
                    })
                })
            } else {
                r_core::regex::regex_search(&pattern, &hay)
            };
            match found {
                Some((start, end)) => {
                    let len = end - start;
                    let abspos = coffset + start;
                    if use_bytes_flag {
                        let bs = *byte_prefix.get(abspos).unwrap_or(&0);
                        let be = *byte_prefix.get(abspos + len).unwrap_or(&bs);
                        positions.push(bs as i32 + 1);
                        lengths.push((be - bs) as i32);
                    } else {
                        positions.push((abspos + 1) as i32);
                        lengths.push(len as i32);
                    }
                    // Advance past the match; zero-width matches step one
                    // character exactly as GNU's global iteration.
                    coffset += start + len.max(1);
                }
                None => break,
            }
        }
        if positions.is_empty() {
            positions.push(-1);
            lengths.push(-1);
        }
        let result = heap.alloc(RObject::Integer(positions));
        let ml = heap.alloc(RObject::Integer(lengths));
        let mut result =
            copy_with_attrib(heap, interner, result, "match.length", ml).map_err(RSignal::from)?;
        // GNU's reporting lattice exactly — the byte arrangement reports
        // only when the flag engaged it or the all-ASCII optimization
        // applied, plain multibyte matching carrying neither attribute.
        let all_ascii = pattern.is_ascii() && texts.iter().all(|t| t.is_ascii());
        if use_bytes_flag || all_ascii {
            let label = if use_bytes_flag { "bytes" } else { "chars" };
            let it = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
            result = copy_with_attrib(heap, interner, result, "index.type", it)
                .map_err(RSignal::from)?;
            let ub = heap.alloc(RObject::Logical(vec![1]));
            result =
                copy_with_attrib(heap, interner, result, "useBytes", ub).map_err(RSignal::from)?;
        }
        elements.push(result);
    }
    Ok(heap.alloc(RObject::List(elements)))
}

/// `gsub(pattern, replacement, x)` — every match replaced per element
/// exactly as GNU's global substitution; sub replaces only the first.
/// Translate POSIX character-class interiors for the fancy engine —
/// backslash literal inside classes exactly as TRE arranges, doubling
/// for the Rust regex syntax exactly as the translation arranges.
fn translate_posix_classes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut in_class = false;
    let mut class_start = false;
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_class {
            if ch == '\\' {
                // POSIX: literal backslash inside classes — double it for
                // the Rust engine exactly as the translation arranges.
                out.push('\\');
                out.push('\\');
                class_start = false;
                continue;
            }
            if ch == ']' && !class_start {
                in_class = false;
                out.push(ch);
                continue;
            }
            out.push(ch);
            if ch != '^' {
                class_start = false;
            }
        } else {
            if ch == '[' {
                in_class = true;
                class_start = true;
                out.push(ch);
                continue;
            }
            if ch == '\\' {
                out.push(ch);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
                continue;
            }
            out.push(ch);
        }
    }
    out
}

pub fn gsub_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 7)?;
    let pattern_raw = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    let replacement = regex_scalar_operand(heap, interner, operands[1], "replacement", caller_env)?;
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let _perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let _use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw.clone()
    };
    if !fixed {
        regex_workspace_guard(&pattern)?;
    }
    let texts: Vec<String> = match heap.object(operands[2]) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => Vec::new(),
    };
    if pattern_raw == "\0NA" {
        let sentinel = interner.intern_string("\0NA");
        return Ok(heap.alloc(RObject::String(vec![sentinel; texts.len()])));
    }
    let replacement_is_na = replacement == "\0NA";
    let out: Vec<r_core::intern::InternedStr> = texts
        .iter()
        .map(|text| {
            if text == "\0NA" {
                return interner.intern_string("\0NA");
            }
            let mut result = String::new();
            let mut cursor = 0usize;
            let mut replaced = 0usize;
            let mut matched_any = false;
            for _ in 0..100_000 {
                if cursor > text.len() {
                    break;
                }
                let original_hay = &text[cursor..];
                let lowered;
                let hay = if ignore_case {
                    lowered = original_hay.to_lowercase();
                    lowered.as_str()
                } else {
                    original_hay
                };
                // GNU's engine lattice exactly — the fancy engine driving
                // both position and captures whenever the pattern compiles,
                // the fallback engine answering the arrangement otherwise.
                // POSIX class interiors treat backslash as literal exactly
                // as the arrangement arranges — translating for the fancy
                // engine exactly as GNU's TRE semantics arrange.
                let fancy_pattern = translate_posix_classes(&pattern);
                let fancy = if fixed {
                    None
                } else {
                    fancy_regex::Regex::new(&fancy_pattern).ok()
                };
                let found = if fixed {
                    hay.find(&pattern).map(|pos| (pos, pos + pattern.len()))
                } else if let Some(re) = &fancy {
                    re.find(hay).ok().flatten().map(|m| (m.start(), m.end()))
                } else {
                    r_core::regex::regex_search(&pattern, hay)
                };
                match found {
                    Some((start, end)) => {
                        let len = end - start;
                        result.push_str(&hay[..start]);
                        // GNU's backreference lattice exactly — \\N in the
                        // replacement expanding to capture group N exactly
                        // as the arrangement arranges, \\ escaping to a
                        // literal backslash exactly as GNU arranges.
                        if fixed {
                            result.push_str(&replacement);
                        } else {
                            let groups: Vec<Option<String>> =
                                fancy_regex::Regex::new(&fancy_pattern)
                                    .ok()
                                    .and_then(|re| {
                                        // Captures must anchor at the match position exactly as the
                                        // arrangement arranges — the search riding the remaining hay.
                                        re.captures(hay).ok().flatten()
                                    })
                                    .map(|caps| {
                                        (0..caps.len())
                                            .map(|g| caps.get(g).map(|m| m.as_str().to_string()))
                                            .collect()
                                    })
                                    .unwrap_or_default();
                            let mut rchars = replacement.chars().peekable();
                            let mut expanded = String::new();
                            while let Some(ch) = rchars.next() {
                                if ch == '\\' {
                                    match rchars.next() {
                                        Some(d @ '1'..='9') => {
                                            let gi = d.to_digit(10).unwrap() as usize;
                                            if let Some(Some(text)) = groups.get(gi) {
                                                expanded.push_str(text);
                                            }
                                        }
                                        Some('\\') => expanded.push('\\'),
                                        Some(other) => {
                                            expanded.push('\\');
                                            expanded.push(other);
                                        }
                                        None => expanded.push('\\'),
                                    }
                                } else {
                                    expanded.push(ch);
                                }
                            }
                            result.push_str(&expanded);
                        }
                        replaced += 1;
                        matched_any = true;
                        cursor += start + len.max(1);
                        if op == SUB_FN {
                            break;
                        }
                    }
                    None => break,
                }
            }
            result.push_str(&text[cursor.min(text.len())..]);
            let _ = replaced;
            if replacement_is_na && matched_any {
                interner.intern_string("\0NA")
            } else {
                interner.intern_string(&result)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn agrep_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Approximate substring matching exactly as GNU's TRE layer:
    // the pattern aligns against the best substring of each text,
    // unit insertion/deletion/substitution costs, fractional
    // max.distance scaled by pattern length and ceiled.
    let operands = eval_args(heap, interner, args, caller_env, 6).unwrap_or_else(|_| {
        let arity = raw_args(heap, args).len();
        eval_args(heap, interner, args, caller_env, arity).unwrap_or_default()
    });
    if operands.len() < 2 {
        return Err(EvalError::TypeError("agrep requires pattern and text").into());
    }
    let pattern_raw = string_operand(heap, interner, operands[0]).unwrap_or_default();
    let texts = string_vec(heap, interner, operands[1]);
    let mut value_form = false;
    let mut use_bytes = false;
    let mut ignore_case = false;
    let mut max_distance = 0.1_f64;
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
        let v = eval(heap, interner, car, caller_env)?;
        match tag_name.as_str() {
            "value" => value_form = logical_scalar(heap, v),
            "useBytes" => use_bytes = logical_scalar(heap, v),
            "ignore.case" => ignore_case = logical_scalar(heap, v),
            "max.distance" => {
                if let Some(RObject::Real(r)) = heap.object(v) {
                    if let Some(first) = r.first() {
                        max_distance = *first;
                    }
                } else if let Some(RObject::Integer(iv)) = heap.object(v)
                    && let Some(first) = iv.first()
                {
                    max_distance = *first as f64;
                }
            }
            _ => {}
        }
        cursor = next;
    }
    let _ = use_bytes;
    let pattern = if ignore_case {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw.clone()
    };
    let plen = pattern.chars().count().max(1) as f64;
    let limit = if max_distance < 1.0 {
        (max_distance * plen).ceil().max(0.0)
    } else {
        max_distance
    };
    let matches: Vec<bool> = texts
        .iter()
        .map(|text| {
            if text.starts_with('\0') {
                return false;
            }
            let target = if ignore_case {
                text.to_lowercase()
            } else {
                text.clone()
            };
            approximate_substring_distance(&pattern, &target) as f64 <= limit
        })
        .collect();
    if id == AGREPL {
        let out: Vec<i32> = matches.iter().map(|m| *m as i32).collect();
        return Ok(heap.alloc(RObject::Logical(out)));
    }
    if value_form {
        let out: Vec<r_core::intern::InternedStr> = texts
            .iter()
            .zip(matches.iter())
            .filter(|(_, m)| **m)
            .map(|(text, _)| interner.intern_string(text))
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    let indices: Vec<i32> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| **m)
        .map(|(i, _)| (i + 1) as i32)
        .collect();
    Ok(heap.alloc(RObject::Integer(indices)))
}
