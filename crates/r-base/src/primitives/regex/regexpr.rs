use super::common::report_tre_compile_error;
use super::perl::Engine;
use super::positions::{MatchRows, PositionInputs, position_inputs};
use super::*;

pub fn regexpr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    match_positions(heap, interner, args, caller_env, false)
}

pub fn gregexpr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    match_positions(heap, interner, args, caller_env, true)
}

/// A positive literal must match its full encoded bytes, even without
/// PCRE2 start optimizations. For simple classes PCRE2's start bitmap
/// also rules out continuation bytes. Negated singletons compile as
/// individual NOT instructions instead and can test an interior byte.
fn requires_leading_byte(pattern: &str, re: &PerlRegex) -> bool {
    use fancy_regex::{Expr, LookAround};

    fn known(expr: &Expr, depth: usize, optimize: bool) -> bool {
        if depth == 0 {
            return false;
        }
        let child = |expr: &Expr| known(expr, depth - 1, optimize);
        match expr {
            Expr::Literal { val, .. } => !val.is_empty(),
            Expr::Delegate { inner, .. } => {
                if let Some(body) = inner.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    let negated = body.strip_prefix('^');
                    let members = negated.unwrap_or(body);
                    if members.chars().count() == 1 {
                        return negated.is_none();
                    }
                    return optimize && !members.contains(r"\p") && !members.contains(r"\P");
                }
                optimize
                    && matches!(
                        inner.as_str(),
                        r"\w" | r"\W" | r"\s" | r"\S" | r"\d" | r"\D"
                    )
            }
            Expr::Concat(nodes) => nodes.first().is_some_and(child),
            Expr::Alt(nodes) => nodes.iter().all(child),
            Expr::Group(node) => child(node),
            Expr::AtomicGroup(node) | Expr::LookAround(node, LookAround::LookAhead) => child(node),
            Expr::Repeat {
                child: node, lo, ..
            } => *lo != 0 && child(node),
            _ => false,
        }
    }

    let Engine::Backend(backend) = &re.0 else {
        return false;
    };
    let prepared = backend.regex.as_str();
    let (body, optimize) = perl_dialect::initial_search(pattern);
    // The prepared spelling resolves octal escapes and quoted literals.
    // For ordinary syntax use the original class, whose negation and
    // cardinality may be obscured by backend normalization.
    let source = if pattern.contains(r"\Q")
        || pattern
            .as_bytes()
            .windows(2)
            .any(|p| p[0] == b'\\' && p[1].is_ascii_digit())
    {
        prepared
    } else {
        body
    };
    if source.len() > 32 * 1024 {
        return false;
    }
    // fancy-regex parses \h and \H as hexadecimal classes. PCRE2's
    // horizontal/vertical whitespace opcodes cannot supply that bitmap.
    // Substitute a width-one wildcard only for this optimizer query.
    let shadow;
    let source = if source.contains(r"\H") || source.contains(r"\V") {
        shadow = source.replace(r"\H", ".").replace(r"\V", ".");
        &shadow
    } else {
        source
    };
    Expr::parse_tree(source).is_ok_and(|tree| known(&tree.expr, 32, optimize))
}

/// After an empty match GNU may resume on a UTF-8 continuation byte.
/// Decide the strategy lazily and at most once per pattern. The bounded
/// control VM can preserve individual byte spans and retry at the next
/// true boundary. Keep the scalar view for unsupported backend features
/// and physical capture layouts requiring a separate remapping.
enum InteriorSearch {
    LeadingByte,
    Bytecode(PerlRegex),
    View,
}

impl InteriorSearch {
    fn new(
        heap: &mut Heap,
        pattern: &str,
        ignore: bool,
        re: &PerlRegex,
    ) -> Result<Self, EvalError> {
        let Engine::Backend(backend) = &re.0 else {
            return Ok(Self::View);
        };
        let _parser = admission::tree(
            heap,
            if backend.regex.as_str().len() > pattern.len() {
                backend.regex.as_str()
            } else {
                pattern
            },
        )?;
        if requires_leading_byte(pattern, re) {
            return Ok(Self::LeadingByte);
        }
        if backend.groups.is_none() && backend.control.is_none() && pattern.len() <= 32 * 1024 {
            match perl_dialect::control::Program::compile(
                heap,
                pattern,
                ignore,
                perl_dialect::Mode::Unicode,
            ) {
                Ok(vm) if vm.names.len() == backend.regex.captures_len() => {
                    return Ok(Self::Bytecode(PerlRegex(Engine::Control(Box::new(vm)))));
                }
                Err(BuildError::Session(error)) => return Err(error),
                _ => {}
            }
        }
        Ok(Self::View)
    }
}

/// R_pcre2_gregexpr advances by *one byte* after an empty match, even
/// inside a UTF-8 scalar. Our matcher requires valid str boundaries.
/// Keep a two-byte gap just after the scalar: a continuation byte is
/// represented there by its U+0080..U+00BF value. The intact prefix is
/// available for lookbehind. Moving this gap only visits each scalar once.
struct ContinuationView {
    text: String,
    gap: usize,
    _charge: r_core::heap::DiagnosticCharge,
}

impl ContinuationView {
    fn new(heap: &mut Heap, text: &str) -> Result<Self, EvalError> {
        let len = text.len().saturating_add(2);
        heap.check_allocation(len, 1)?;
        let mut view = String::new();
        view.try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        let charge = heap.reserve_diagnostic(view.capacity())?;
        view.push('\u{80}');
        view.push_str(text);
        Ok(Self {
            text: view,
            gap: 0,
            _charge: charge,
        })
    }

    fn resume(&mut self, text: &str, cursor: usize, end: usize) -> &str {
        let proxy = char::from(text.as_bytes()[cursor]);
        debug_assert_eq!(proxy.len_utf8(), 2);
        let mut buf = [0; 6];
        if end == self.gap {
            self.text
                .replace_range(end..end + 2, proxy.encode_utf8(&mut buf));
        } else {
            for ch in text[self.gap..end].chars() {
                let n = ch.encode_utf8(&mut buf).len();
                proxy.encode_utf8(&mut buf[n..]);
                let replacement = std::str::from_utf8(&buf[..n + 2]).expect("two encoded scalars");
                self.text
                    .replace_range(self.gap..self.gap + n + 2, replacement);
                self.gap += n;
            }
        }
        &self.text
    }
}

fn match_positions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    global: bool,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 6, &roots)?;
    let ignore = gnu_boolean_scalar(heap, interner, operands[2])?;
    let perl = gnu_boolean_scalar(heap, interner, operands[3])?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[4])?;
    let bytes = gnu_boolean_scalar(heap, interner, operands[5])?;
    let (ignore, perl) = fixed_flags(heap, interner, caller_env, fixed, ignore, perl)?;
    let PositionInputs {
        pattern,
        _pattern_charge,
        _subject_charge,
        subjects,
        bytes,
        wide,
        label,
    } = position_inputs(
        heap,
        interner,
        operands[0],
        operands[1],
        bytes,
        !fixed && !perl,
        caller_env,
    )?;
    let compiled = if perl {
        Some(compile_perl_with_report(
            heap,
            interner,
            &pattern,
            ignore,
            bytes || label.is_some(),
            caller_env,
        )?)
    } else {
        None
    };
    let wide_tre = wide && label.is_none();
    let has_refs = if fixed || perl {
        false
    } else {
        match r_core::regex::SessionPattern::validate(heap, &pattern)? {
            Ok(has_refs) => has_refs,
            // Wide TRE passes a null narrow pattern to GNU reg_report.
            Err(err) if wide_tre => {
                return Err(EvalError::Condition(format!(
                    "invalid regular expression, reason '{}'",
                    err.reason()
                ))
                .into());
            }
            Err(err) => {
                return Err(report_tre_compile_error(
                    heap, interner, &pattern, err, caller_env,
                ));
            }
        }
    };
    let mut backrefs = has_refs
        .then(|| r_core::regex::BackrefPattern::new(heap, &pattern, ignore, wide_tre))
        .transpose()?;
    let posix = (!fixed && !perl && !has_refs)
        .then(|| r_core::regex::SessionPattern::positions(heap, &pattern, ignore, wide_tre))
        .transpose()?;
    let count = compiled
        .as_ref()
        .map_or(0, |r| r.capture_names().skip(1).count());
    let (mut groups, _groups_charge) = workspace_vec(heap, count)?;
    if let Some(re) = &compiled {
        groups.extend(re.capture_names().skip(1).map(Option::unwrap_or_default));
    }
    let mut interior = None;
    let keep_start = perl && global && pattern.contains(r"\G");
    let mut rows = MatchRows::default();
    if !global {
        // Every subject contributes a row, including NA and no match.
        rows.reserve(heap, subjects.len(), groups.len())?;
    }
    let (mut results, result_charge) =
        workspace_vec(heap, if global { subjects.len() } else { 0 })?;
    let mut warnings = 0;
    for (element, id) in subjects.into_iter().enumerate() {
        let missing = interner.string_bytes(id) == b"\0NA";
        if wide && invalid_wide_input(heap, interner, id, caller_env)? {
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is invalid", element + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            rows.push(heap, -1, -1, groups.len())?;
        } else if !missing {
            let original_len = interner.string_bytes(id).len();
            let (text, _text_charge) = position_text(heap, interner, id, bytes)?;
            let count = text.chars().count();
            let (mut offsets, _offset_charge) = workspace_vec(heap, count.saturating_add(1))?;
            offsets.extend(text.char_indices().map(|(i, _)| i));
            offsets.push(text.len());
            let (mut chars, _chars_charge) = workspace_vec(
                heap,
                if posix.is_some() || has_refs {
                    count
                } else {
                    0
                },
            )?;
            if posix.is_some() || has_refs {
                chars.extend(text.chars());
            }
            let position = |i: usize| offsets.partition_point(|&b| b < i);
            let start_rows = rows.positions.len();
            let mut cursor = 0;
            let mut continuation = None;
            if global && pattern.is_empty() && (fixed || perl) {
                // GNU's empty fixed/Perl fast paths advance one input byte.
                let count = (if bytes { original_len } else { text.len() }).max(1);
                rows.reserve(heap, count, 0)?;
                for i in 0..count {
                    if i.is_multiple_of(512) {
                        heap.check_numerical_limits()?;
                    }
                    let pos = if !bytes && perl && !fixed {
                        position(i)
                    } else {
                        i
                    };
                    rows.push(heap, pos as i32 + 1, 0, 0)?;
                }
            } else {
                // Unlike TRE, PCRE attempts the initial match on an empty subject.
                while cursor < text.len() || (cursor == 0 && (!global || perl)) {
                    if rows.positions.len().is_multiple_of(512) {
                        heap.check_numerical_limits()?;
                    }
                    let project = |start: usize, end: usize| {
                        let first = position(start);
                        let mut length = position(end).saturating_sub(first);
                        // GNU's getNc counts the prefix and the matched
                        // substring independently. A partial leading scalar
                        // contributes one unit per remaining continuation byte.
                        if end > start && !text.is_char_boundary(start) {
                            length += offsets[first].min(end) - start;
                        }
                        (first as i32 + 1, length as i32)
                    };
                    let span = if let Some(re) = &compiled {
                        let (re, at, inside) = if !text.is_char_boundary(cursor)
                            && matches!(&re.0, Engine::Backend(_))
                        {
                            let search = match &mut interior {
                                Some(search) => search,
                                None => interior
                                    .insert(InteriorSearch::new(heap, &pattern, ignore, re)?),
                            };
                            match search {
                                InteriorSearch::LeadingByte => {
                                    (re, offsets[position(cursor)], false)
                                }
                                InteriorSearch::Bytecode(program) => (&*program, cursor, false),
                                InteriorSearch::View => (re, offsets[position(cursor)], true),
                            }
                        } else {
                            (re, cursor, false)
                        };
                        let subject = if inside {
                            let view = match &mut continuation {
                                Some(view) => view,
                                None => continuation.insert(ContinuationView::new(heap, &text)?),
                            };
                            view.resume(&text, cursor, at)
                        } else {
                            text.as_str()
                        };
                        let (caps, projected) = if inside
                            && let Engine::Backend(backend) = &re.0
                            && backend.control.is_none()
                            && !keep_start
                        {
                            backend
                                .at_continuation(subject, &text, at)
                                .map_err(|e| EvalError::Condition(e.to_string()))?
                        } else {
                            (
                                re.reported(subject, at, element, heap, interner, caller_env)?,
                                inside,
                            )
                        };
                        let original = |index: usize| {
                            if !projected || index < at {
                                index
                            } else if index == at {
                                cursor
                            } else {
                                index - 2
                            }
                        };
                        let Some(caps) = caps else { break };
                        rows.reserve(heap, rows.positions.len() + 1, groups.len())?;
                        for g in 1..=groups.len() {
                            rows.captures.push(caps.get(g).map_or((0, 0), |m| {
                                project(original(m.start()), original(m.end()))
                            }));
                        }
                        caps.get(0)
                            .map(|m| (original(m.start()), original(m.end())))
                    } else if let Some(re) = &mut backrefs {
                        re.find(heap, &chars, position(cursor))?
                            .map(|(a, b)| (offsets[a], offsets[b]))
                    } else if let Some(re) = &posix {
                        re.find(&chars, position(cursor))
                            .map(|(a, b)| (offsets[a], offsets[b]))
                    } else {
                        text[cursor..]
                            .find(pattern.as_str())
                            .map(|a| (cursor + a, cursor + a + pattern.len()))
                    };
                    let Some((a, b)) = span else { break };
                    let (start, len) = project(a, b);
                    rows.push(heap, start, len, groups.len())?;
                    if !global {
                        break;
                    }
                    if a != b && b > cursor {
                        cursor = b
                    } else if perl && !bytes {
                        cursor = b.max(cursor) + 1;
                    } else if let Some(next) = offsets.get(position(b.max(cursor)) + 1) {
                        cursor = *next
                    } else {
                        break;
                    }
                }
            }
            if rows.positions.len() == start_rows {
                rows.push(heap, -1, -1, groups.len())?;
                rows.captures
                    .extend(std::iter::repeat_n((-1, -1), groups.len()));
            }
        } else {
            let na = r_core::object::NA_INTEGER;
            rows.push(heap, na, na, if global { 0 } else { groups.len() })?;
            if !global {
                rows.captures
                    .extend(std::iter::repeat_n((na, na), groups.len()));
            }
        }
        if global {
            let row = std::mem::take(&mut rows);
            results.push(roots.protect(row.into_value(
                heap,
                interner,
                if missing { &[] } else { &groups },
                if missing { None } else { label },
            )?));
        }
    }
    if global {
        drop(result_charge);
        Ok(heap.alloc(RObject::List(results)))
    } else {
        rows.into_value(heap, interner, &groups, label)
    }
}

/// pcre_config — the fixed capability quadruple. The new world's regex
/// engine is Unicode-correct throughout, JIT-less, and stack-safe.
pub fn pcre_config_primitive(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let vals = heap.alloc(RObject::Logical(vec![1, 1, 1, 0]));
    let names: Vec<_> = ["UTF-8", "Unicode properties", "JIT", "stack"]
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, vals, "names", names_obj).map_err(RSignal::from)
}
