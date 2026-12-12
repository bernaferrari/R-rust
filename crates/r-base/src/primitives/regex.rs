use super::*;
mod perl_dialect;

/// GNU grep.c's `reg_report` arrangement: TRE compile failures first
/// signal the compilation warning and then raise the invalid-regexp error
/// with the same `tre_regerror` reason text. Letting the warning machinery
/// run here is semantically important — options(warn=2) converts this to
/// the warning-derived error before the invalid-regexp error can fire.
fn report_tre_compile_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern: &str,
    error: r_core::regex::PosixRegexError,
    caller_env: ValueId,
) -> RSignal {
    let reason = error.reason();
    let warning = format!("TRE pattern compilation error '{reason}'");
    if let Err(signal) = signal_warning(heap, interner, &warning, caller_env) {
        return signal;
    }
    EvalError::Condition(format!(
        "invalid regular expression '{pattern}', reason '{reason}'"
    ))
    .into()
}

pub(super) fn validate_tre_pattern(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    match r_core::regex::validate_posix_ere(pattern) {
        Ok(()) => Ok(()),
        Err(error) => Err(report_tre_compile_error(
            heap, interner, pattern, error, caller_env,
        )),
    }
}

/// Compiled Perl matcher plus the startup-verb match-time arrangement that
/// fancy-regex cannot encode in the pattern itself.
struct Backend {
    regex: fancy_regex::Regex,
    control: Option<CompiledControl>,
    not_empty_atstart: bool,
}

struct CompiledControl {
    probes: Vec<fancy_regex::Regex>,
    actions: Vec<perl_dialect::FlatControlAction>,
}

impl Backend {
    fn next_position(text: &str, pos: usize) -> Option<usize> {
        text[pos..].chars().next().map(|ch| pos + ch.len_utf8())
    }

    fn controlled_captures_from_pos<'t>(
        &self,
        control: &CompiledControl,
        text: &'t str,
        pos: usize,
    ) -> fancy_regex::Result<Option<fancy_regex::Captures<'t, str>>> {
        let mut at = pos;
        loop {
            let input = fancy_regex::RegexInput::new(text)
                .from_pos(at)
                .anchored(true);
            if let Some(captures) = self.regex.captures_input(input)? {
                return Ok(Some(captures));
            }

            let mut triggered = None;
            for index in (0..control.actions.len()).rev() {
                let probe_input = fancy_regex::RegexInput::new(text)
                    .from_pos(at)
                    .anchored(true);
                if let Some(captures) = control.probes[index].captures_input(probe_input)? {
                    triggered = captures.get(0).map(|marker| (index, marker.end()));
                    break;
                }
            }
            let next = Self::next_position(text, at);
            match triggered.map(|(index, end)| (control.actions[index], end)) {
                Some((perl_dialect::FlatControlAction::Commit, _)) => return Ok(None),
                Some((perl_dialect::FlatControlAction::Skip, end)) if end > at => at = end,
                _ => {
                    let Some(next_at) = next else { return Ok(None) };
                    at = next_at;
                }
            }
            if at > text.len() {
                return Ok(None);
            }
        }
    }

    fn raw_captures_from_pos<'t>(
        &self,
        text: &'t str,
        pos: usize,
    ) -> fancy_regex::Result<Option<fancy_regex::Captures<'t, str>>> {
        if let Some(control) = &self.control {
            self.controlled_captures_from_pos(control, text, pos)
        } else {
            self.regex.captures_from_pos(text, pos)
        }
    }

    fn captures_from_pos<'t>(
        &self,
        text: &'t str,
        pos: usize,
    ) -> fancy_regex::Result<Option<fancy_regex::Captures<'t, str>>> {
        let result = self.raw_captures_from_pos(text, pos)?;
        if self.not_empty_atstart
            && let Some(caps) = result.as_ref()
            && let Some(m) = caps.get(0)
            && m.start() == pos
            && m.end() == pos
        {
            // PCRE2_NOTEMPTY_ATSTART rejects only an empty match beginning
            // exactly at the requested start offset. The match engine then
            // retries one input character later; an empty match at that later
            // position is acceptable.
            let Some(ch) = text[pos..].chars().next() else {
                return Ok(None);
            };
            return self.raw_captures_from_pos(text, pos + ch.len_utf8());
        }
        Ok(result)
    }
}

pub(super) struct PerlRegex(Engine);
enum Engine {
    Backend(Box<Backend>),
    Control(Box<perl_dialect::control::Program>),
}

pub(super) struct PerlMatch<'t> {
    text: &'t str,
    start: usize,
    end: usize,
}

impl<'t> PerlMatch<'t> {
    pub(super) fn start(&self) -> usize {
        self.start
    }
    pub(super) fn end(&self) -> usize {
        self.end
    }
    fn as_str(&self) -> &'t str {
        self.text
    }
}

enum PerlCaptures<'t> {
    Backend(fancy_regex::Captures<'t, str>),
    Control(&'t str, Vec<(usize, usize)>),
}

impl<'t> PerlCaptures<'t> {
    fn get(&self, group: usize) -> Option<PerlMatch<'t>> {
        match self {
            Self::Backend(caps) => {
                let m = caps.get(group)?;
                Some(PerlMatch {
                    text: m.as_str(),
                    start: m.start(),
                    end: m.end(),
                })
            }
            Self::Control(text, spans) => {
                let &(start, end) = spans.get(group)?;
                Some(PerlMatch {
                    text: text.get(start..end)?,
                    start,
                    end,
                })
            }
        }
    }
    fn len(&self) -> usize {
        match self {
            Self::Backend(caps) => caps.len(),
            Self::Control(_, spans) => spans.len(),
        }
    }
}

impl PerlRegex {
    fn captures_from_pos<'t>(
        &self,
        text: &'t str,
        pos: usize,
    ) -> Result<Option<PerlCaptures<'t>>, String> {
        match &self.0 {
            Engine::Backend(re) => re
                .captures_from_pos(text, pos)
                .map(|c| c.map(PerlCaptures::Backend))
                .map_err(|e| e.to_string()),
            Engine::Control(re) => re
                .run(text, pos)
                .map(|c| c.map(|spans| PerlCaptures::Control(text, spans)))
                .map_err(str::to_owned),
        }
    }

    fn reported<'t>(
        &self,
        text: &'t str,
        pos: usize,
        element: usize,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        env: ValueId,
    ) -> Result<Option<PerlCaptures<'t>>, RSignal> {
        match self.captures_from_pos(text, pos) {
            Ok(m) => Ok(m),
            Err(err) if matches!(self.0, Engine::Control(_)) => {
                signal_warning(
                    heap,
                    interner,
                    &format!("PCRE error\n\t'{err}'\n\tfor element {}", element + 1),
                    env,
                )?;
                Ok(None)
            }
            Err(err) => Err(EvalError::Condition(err).into()),
        }
    }

    pub(super) fn find_delimiter<'t>(
        &self,
        text: &'t str,
        element: usize,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        env: ValueId,
    ) -> Result<Option<PerlMatch<'t>>, RSignal> {
        self.reported(text, 0, element, heap, interner, env)
            .map(|c| c.and_then(|caps| caps.get(0)))
    }
    fn is_match(&self, text: &str) -> Result<bool, String> {
        self.captures_from_pos(text, 0).map(|m| m.is_some())
    }
    fn capture_names(&self) -> Box<dyn Iterator<Item = Option<&str>> + '_> {
        match &self.0 {
            Engine::Backend(re) => Box::new(re.regex.capture_names()),
            Engine::Control(re) => Box::new(re.names.iter().map(Option::as_deref)),
        }
    }
}

/// Compile a Perl pattern with GNU's PCRE2 diagnostic surface. The
/// warning carries PCRE's reason and the suffix at its error offset; the
/// error itself deliberately omits the reason exactly as grep.c arranges.
pub(super) fn compile_perl_with_report(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern: &str,
    ignore_case: bool,
    caller_env: ValueId,
) -> Result<PerlRegex, RSignal> {
    if let Some((reason, offset)) = perl_dialect::diagnose(pattern) {
        let at = pattern.get(offset..).unwrap_or("");
        let warning = format!("PCRE pattern compilation error\n\t'{reason}'\n\tat '{at}'");
        signal_warning(heap, interner, &warning, caller_env)?;
        return Err(EvalError::Condition(format!("invalid regular expression '{pattern}'")).into());
    }
    compile_perl(pattern, ignore_case)
}

pub(super) fn compile_perl(pattern: &str, ignore_case: bool) -> Result<PerlRegex, RSignal> {
    regex_workspace_guard(pattern)?;
    let invalid = || EvalError::Condition(format!("invalid regular expression '{pattern}'"));
    let rewritten = perl_dialect::rewrite_controls(pattern);
    if (rewritten.is_none() || pattern.contains("(*LIMIT_")) && perl_dialect::needs_program(pattern)
    {
        let program =
            perl_dialect::control::Program::compile(pattern, ignore_case).ok_or_else(invalid)?;
        return Ok(PerlRegex(Engine::Control(Box::new(program))));
    }
    let rewritten_source = rewritten
        .as_ref()
        .map_or(pattern, |rewrite| rewrite.source.as_str());
    let prepare_source = |source: &str| {
        perl_dialect::prepare(source, ignore_case).map_err(|msg| {
            if msg.contains("memory limit") {
                EvalError::Condition(msg.into())
            } else {
                invalid()
            }
        })
    };
    let source = prepare_source(rewritten_source)?;
    let build = |source: &str, not_empty: bool| {
        let mut builder = fancy_regex::RegexBuilder::new(source);
        builder.case_insensitive(ignore_case);
        if not_empty {
            builder.find_not_empty(true);
        }
        builder.build()
    };
    let not_empty = perl_dialect::not_empty(pattern);
    let control = if let Some(rewrite) = rewritten {
        if rewrite.actions.is_empty() {
            None
        } else {
            let mut probes = Vec::with_capacity(rewrite.probes.len());
            for probe in &rewrite.probes {
                let probe_source = prepare_source(probe)?;
                probes.push(build(&probe_source, false).map_err(|_| invalid())?);
            }
            Some(CompiledControl {
                probes,
                actions: rewrite.actions,
            })
        }
    } else {
        None
    };
    let built = match build(&source, not_empty) {
        Err(fancy_regex::Error::CompileError(error))
            if matches!(
                error.as_ref(),
                fancy_regex::CompileError::PatternCanNeverMatch
            ) =>
        {
            // PCRE accepts an always-empty NOTEMPTY pattern as a valid regex
            // that simply never matches. fancy-regex refuses that degenerate
            // combination at compile time, so make the never-matching control
            // flow explicit instead of misreporting the pattern as invalid.
            build(&format!("{source}(*FAIL)"), false)
        }
        result => result,
    };
    built
        .map(|regex| {
            PerlRegex(Engine::Backend(Box::new(Backend {
                regex,
                control,
                not_empty_atstart: perl_dialect::not_empty_atstart(pattern),
            })))
        })
        .map_err(|_| invalid().into())
}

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
    Ok(interner.utf8_text(vals[0]).into_owned())
}

fn regex_subject_ids(heap: &Heap, value: ValueId) -> &[r_core::intern::InternedStr] {
    match heap.object(value) {
        Some(RObject::String(ids)) => ids,
        _ => &[],
    }
}

fn regex_subjects(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    regex_subject_ids(heap, value)
        .iter()
        .map(|id| interner.utf8_text(*id).into_owned())
        .collect()
}

pub(super) fn fixed_flags(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    fixed: bool,
    ignore_case: bool,
    perl: bool,
) -> Result<(bool, bool), RSignal> {
    if !fixed {
        return Ok((ignore_case, perl));
    }
    for (enabled, flag) in [(ignore_case, "ignore.case"), (perl, "perl")] {
        if enabled {
            signal_warning(
                heap,
                interner,
                &format!("argument '{flag} = TRUE' will be ignored"),
                caller_env,
            )?;
        }
    }
    Ok((false, false))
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
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 8, &roots)?;
    let x_arg = operands[1];
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let value_mode = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let invert = gnu_boolean_scalar(heap, interner, operands[7]).map_err(RSignal::from)?;
    let (ignore_case, perl) = fixed_flags(heap, interner, caller_env, fixed, ignore_case, perl)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    let subjects = regex_subject_ids(heap, x_arg).to_vec();

    // GNU's NA-pattern lattice: grep/grepl answer one missing value per
    // input element regardless of mode; value=TRUE is a character missing
    // vector rather than a selection.
    if interner.string_bytes(pattern_id) == b"\0NA" {
        if logical {
            return Ok(heap.alloc(RObject::Logical(vec![
                r_core::object::NA_INTEGER;
                subjects.len()
            ])));
        }
        if value_mode {
            let sentinel = interner.intern_string("\0NA");
            let out = heap.alloc(RObject::String(vec![sentinel; subjects.len()]));
            if let Some(names) = get_attrib(heap, interner, x_arg, "names") {
                return copy_with_attrib(heap, interner, out, "names", names)
                    .map_err(RSignal::from);
            }
            return Ok(out);
        }
        return Ok(heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER;
            subjects.len()
        ])));
    }

    // GNU do_grep chooses an encoding for the entire input. Byte marks
    // suppress translation for all subjects. Validate before creating any
    // lossy display string, or a malformed suffix can still match a prefix.
    let native = heap.io.native_encoding;
    let all = std::iter::once(&pattern_id).chain(&subjects);
    let use_bytes = use_bytes
        || all
            .clone()
            .any(|&id| interner.enc_mark(id) == EncMark::Bytes);
    let utf8 = !use_bytes
        && ((!fixed && native == NativeEncoding::Utf8)
            || all.clone().any(|&id| {
                interner.enc_mark(id) == EncMark::Utf8
                    || (native != NativeEncoding::Latin1
                        && interner.enc_mark(id) == EncMark::Latin1)
            }));
    let wide = utf8 && !fixed && !perl;
    let reason = if wide {
        "invalid"
    } else if utf8 {
        "invalid UTF-8"
    } else {
        "invalid in this locale"
    };
    let invalid = |interner: &SymbolInterner, id| {
        !use_bytes
            && !interner.string_is_valid_utf8(id)
            && (interner.enc_mark(id) == EncMark::Utf8
                || (interner.enc_mark(id) == EncMark::Unknown && native == NativeEncoding::Utf8))
    };
    let wide_warning =
        |heap: &mut Heap, interner: &mut SymbolInterner, id| -> Result<(), RSignal> {
            if wide {
                let shown = strings::utf8_byte_substitute(interner.string_bytes(id));
                signal_warning(
                    heap,
                    interner,
                    &format!("unable to translate '{shown}' to a wide string"),
                    caller_env,
                )?;
            }
            Ok(())
        };
    if invalid(interner, pattern_id) {
        wide_warning(heap, interner, pattern_id)?;
        return Err(EvalError::Condition(format!("regular expression is {reason}")).into());
    }
    let decode = |interner: &SymbolInterner, id| {
        if use_bytes {
            bytes_as_regex_text(interner.string_bytes(id))
        } else {
            interner.utf8_text(id).into_owned()
        }
    };
    let pattern_raw = decode(interner, pattern_id);
    let pattern = if ignore_case && !perl {
        pattern_raw.to_lowercase()
    } else {
        pattern_raw.clone()
    };
    if !fixed && !perl {
        regex_workspace_guard(&pattern)?;
        validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
    }
    let posix = (!fixed && !perl)
        .then(|| r_core::regex::SessionPattern::search(heap, &pattern))
        .transpose()?;
    let compiled = if perl && !fixed {
        Some(compile_perl_with_report(
            heap,
            interner,
            &pattern_raw,
            ignore_case,
            caller_env,
        )?)
    } else {
        None
    };
    let mut warnings = 0;
    let mut matches = Vec::with_capacity(subjects.len());
    for (i, &id) in subjects.iter().enumerate() {
        if invalid(interner, id) {
            wide_warning(heap, interner, id)?;
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is {reason}", i + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            matches.push(false);
            continue;
        }
        if interner.string_bytes(id) == b"\0NA" {
            matches.push(invert);
            continue;
        }
        let text = decode(interner, id);
        let haystack = if ignore_case && !perl {
            text.to_lowercase()
        } else {
            text
        };
        let found = if fixed {
            haystack.contains(&pattern)
        } else if let Some(re) = &compiled {
            re.reported(&haystack, 0, i, heap, interner, caller_env)?
                .is_some()
        } else {
            let primary = posix
                .as_ref()
                .is_some_and(|re| re.find(&haystack.chars().collect::<Vec<_>>(), 0).is_some());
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
        matches.push(found != invert);
    }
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
        let out = selected.iter().map(|index| subjects[*index]).collect();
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

fn regex_text(text: &str, bytes: bool) -> std::borrow::Cow<'_, str> {
    if bytes && !text.is_ascii() {
        text.bytes().map(char::from).collect::<String>().into()
    } else {
        text.into()
    }
}

#[derive(Default)]
struct MatchRows {
    positions: Vec<i32>,
    lengths: Vec<i32>,
    captures: Vec<(i32, i32)>,
}

impl MatchRows {
    fn push(&mut self, position: i32, len: i32) {
        self.positions.push(position);
        self.lengths.push(len);
    }

    fn into_value(
        self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        group_names: &[String],
        index_type: Option<&str>,
    ) -> EvalResult {
        let n = self.positions.len();
        let start = heap.alloc(RObject::Integer(self.positions));
        let len = heap.alloc(RObject::Integer(self.lengths));
        let mut result = copy_with_attrib(heap, interner, start, "match.length", len)?;
        if let Some(label) = index_type {
            let index = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
            result = copy_with_attrib(heap, interner, result, "index.type", index)?;
            let bytes = heap.alloc(RObject::Logical(vec![1]));
            result = copy_with_attrib(heap, interner, result, "useBytes", bytes)?;
        }
        let g = group_names.len();
        if g > 0 {
            let names = heap.alloc(RObject::String(
                group_names
                    .iter()
                    .map(|n| interner.intern_string(n))
                    .collect(),
            ));
            let dim = heap.alloc(RObject::Integer(vec![n as i32, g as i32]));
            let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, names]));
            for (which, name) in ["capture.start", "capture.length"].into_iter().enumerate() {
                let mut values = Vec::with_capacity(n * g);
                for col in 0..g {
                    for row in 0..n {
                        let (pos, len) = self.captures[row * g + col];
                        values.push(if which == 0 { pos } else { len });
                    }
                }
                let matrix = heap.alloc(RObject::Integer(values));
                let matrix = copy_with_attrib(heap, interner, matrix, "dim", dim)?;
                let matrix = copy_with_attrib(heap, interner, matrix, "dimnames", dimnames)?;
                result = copy_with_attrib(heap, interner, result, name, matrix)?;
            }
            result = copy_with_attrib(heap, interner, result, "capture.names", names)?;
        }
        Ok(result)
    }
}

/// grepRaw(pattern, x) — GNU's byte-oriented matching lattice exactly as
/// grep.c's do_grepraw arranges: the R-level wrapper's character coercion
/// (charToRaw through as.character) lands here directly, positions are
/// 1-based byte offsets, and the fixed lattice searches by hand exactly as
/// fgrepraw1 arranges since TRE's REG_LITERAL mishandles embedded NULs.
pub fn grep_raw_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's R-level wrapper re-matches every supplied argument by tag
    // exactly as its formals arrange — pattern, x, offset, ignore.case,
    // fixed, value, all, invert — the unsupplied positions riding their
    // defaults. The primitive receives the user's pairlist directly in
    // this port, so the same tag matching lands here positionally.
    let mut slots: Vec<Option<ValueId>> = vec![None; 8];
    let names = [
        "pattern",
        "x",
        "offset",
        "ignore.case",
        "fixed",
        "value",
        "all",
        "invert",
    ];
    let mut cursor = args;
    let mut positional = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", positional + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let slot = match tag_name.as_deref() {
            Some(tagged) => names.iter().position(|n| *n == tagged),
            None => {
                let pos = positional;
                positional += 1;
                (pos < 8).then_some(pos)
            }
        };
        if let Some(idx) = slot {
            slots[idx] = Some(forced);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut operands: Vec<ValueId> = Vec::with_capacity(8);
    for slot in &slots {
        operands.push(slot.unwrap_or(ValueId::NIL));
    }
    let raw_bytes = |heap: &Heap, v: ValueId| -> Option<Vec<u8>> {
        match heap.object(v) {
            Some(RObject::Raw(bytes)) => Some(bytes.clone()),
            _ => {
                let text = string_vec(heap, interner, v);
                if text.is_empty() {
                    None
                } else {
                    Some(text[0].as_bytes().to_vec())
                }
            }
        }
    };
    if operands.is_empty() || operands[0] == ValueId::NIL {
        return Err(EvalError::TypeError("invalid 'pattern' argument").into());
    }
    let pattern =
        raw_bytes(heap, operands[0]).ok_or(EvalError::TypeError("invalid 'pattern' argument"))?;
    if operands.len() < 2 || operands[1] == ValueId::NIL {
        return Err(EvalError::TypeError("invalid 'text' argument").into());
    }
    let text =
        raw_bytes(heap, operands[1]).ok_or(EvalError::TypeError("invalid 'text' argument"))?;
    let int_scalar = |heap: &Heap, v: ValueId| -> i64 {
        match heap.object(v) {
            Some(RObject::Integer(vals)) if !vals.is_empty() => vals[0] as i64,
            Some(RObject::Real(vals)) if !vals.is_empty() => vals[0] as i64,
            Some(RObject::Logical(vals)) if !vals.is_empty() => vals[0] as i64,
            _ => 1,
        }
    };
    let bool_scalar = |heap: &Heap, v: ValueId, default: bool| -> bool {
        match heap.object(v) {
            Some(RObject::Logical(vals)) if !vals.is_empty() => {
                vals[0] != 0 && vals[0] != r_core::object::NA_INTEGER
            }
            _ => default,
        }
    };
    let offset = operands.get(2).map(|v| int_scalar(heap, *v)).unwrap_or(1);
    let ignore_case = operands
        .get(3)
        .map(|v| bool_scalar(heap, *v, false))
        .unwrap_or(false);
    let fixed = operands
        .get(4)
        .map(|v| bool_scalar(heap, *v, false))
        .unwrap_or(false);
    let value = operands
        .get(5)
        .map(|v| bool_scalar(heap, *v, false))
        .unwrap_or(false);
    let all = operands
        .get(6)
        .map(|v| bool_scalar(heap, *v, false))
        .unwrap_or(false);
    let invert = operands
        .get(7)
        .map(|v| bool_scalar(heap, *v, false))
        .unwrap_or(false);

    // GNU's argument-ordering warnings exactly as do_grepraw arranges —
    // fixed matching never consults case folding, and position inversion
    // only composes with value extraction.
    if fixed && ignore_case {
        signal_warning(
            heap,
            interner,
            "argument 'ignore.case = TRUE' will be ignored",
            caller_env,
        )?;
    }
    let invert = if invert && !value {
        signal_warning(
            heap,
            interner,
            "argument 'invert = TRUE' will be ignored",
            caller_env,
        )?;
        false
    } else {
        invert
    };

    if offset < 1 {
        return Err(EvalError::TypeError("invalid 'offset' argument").into());
    }
    let empty_int: Vec<i32> = Vec::new();
    if offset as usize > text.len().max(1) && !text.is_empty() {
        return Ok(heap.alloc(RObject::Integer(empty_int)));
    }
    if (offset as usize) > text.len() {
        return Ok(heap.alloc(RObject::Integer(empty_int)));
    }
    let start = (offset - 1).max(0) as usize;

    // Byte-oriented fixed search exactly as fgrepraw1 arranges — the first
    // position at or after `from` whose byte window equals the pattern.
    let fixed_find = |text: &[u8], pat: &[u8], from: usize| -> Option<usize> {
        if pat.is_empty() || from >= text.len() || pat.len() > text.len() {
            return None;
        }
        let mut pos = from;
        while pos + pat.len() <= text.len() {
            if &text[pos..pos + pat.len()] == pat {
                return Some(pos);
            }
            pos += 1;
        }
        None
    };

    let raw_result =
        |heap: &mut Heap, bytes: &[u8]| -> ValueId { heap.alloc(RObject::Raw(bytes.to_vec())) };

    if fixed {
        if pattern.is_empty() {
            return Ok(heap.alloc(match (value, all) {
                (true, true) => RObject::List(Vec::new()),
                (true, false) => RObject::Raw(Vec::new()),
                _ => RObject::Integer(empty_int),
            }));
        }
        if !all {
            match fixed_find(&text, &pattern, start) {
                None => {
                    if invert {
                        return Ok(if value {
                            raw_result(heap, &text)
                        } else {
                            heap.alloc(RObject::Integer(vec![1]))
                        });
                    }
                    return Ok(heap.alloc(if value {
                        RObject::Raw(Vec::new())
                    } else {
                        RObject::Integer(Vec::new())
                    }));
                }
                Some(pos) => {
                    if invert {
                        if !value {
                            let answer = if pos == 0 { pattern.len() + 1 } else { 1 };
                            return Ok(heap.alloc(RObject::Integer(vec![answer as i32])));
                        }
                        let mut bytes = Vec::new();
                        bytes.extend_from_slice(&text[..pos]);
                        bytes.extend_from_slice(&text[pos + pattern.len()..]);
                        return Ok(raw_result(heap, &bytes));
                    }
                    if !value {
                        return Ok(heap.alloc(RObject::Integer(vec![(pos + 1) as i32])));
                    }
                    return Ok(raw_result(heap, &pattern));
                }
            }
        }
        // all=TRUE fixed: every non-overlapping position exactly as the
        // one-pass sequential search arranges.
        let mut positions: Vec<i32> = Vec::new();
        let mut cursor = start;
        while cursor < text.len() {
            match fixed_find(&text, &pattern, cursor) {
                None => break,
                Some(pos) => {
                    positions.push((pos + 1) as i32);
                    cursor = pos + pattern.len();
                }
            }
        }
        if invert {
            // GNU's strsplit-like inversion: the byte segments between
            // matches ride a list exactly as the arrangement arranges.
            if positions.is_empty() {
                return Ok(raw_result(heap, &text));
            }
            let mut segments: Vec<ValueId> = Vec::new();
            let mut pos = 0usize;
            for &m in &positions {
                let mstart = (m - 1) as usize;
                segments.push(raw_result(heap, &text[pos..mstart]));
                pos = mstart + pattern.len();
            }
            segments.push(raw_result(heap, &text[pos..]));
            let list = heap.alloc(RObject::List(segments));
            return Ok(list);
        }
        if value {
            // value=TRUE with all=TRUE answers a list repeating the pattern
            // once per match, exactly as do_grepraw's rep(pat, nmatches).
            let items: Vec<ValueId> = positions
                .iter()
                .map(|_| raw_result(heap, &pattern))
                .collect();
            return Ok(heap.alloc(RObject::List(items)));
        }
        return Ok(heap.alloc(RObject::Integer(positions)));
    }

    // Regex lattice — the POSIX ERE machinery matches over the byte text
    // mapped through latin1 exactly as GNU's byte-oriented regexec
    // arranges positions.
    let pattern_text = String::from_utf8_lossy(&pattern).to_string();
    validate_tre_pattern(heap, interner, &pattern_text, caller_env)?;
    let text_chars: Vec<char> = text.iter().map(|&b| b as char).collect();
    let posix = r_core::regex::SessionPattern::search(heap, &pattern_text)?;
    let mut positions: Vec<(usize, usize)> = Vec::new();
    let mut cursor = start;
    while cursor <= text_chars.len() {
        match posix.find(&text_chars, cursor) {
            None => break,
            Some((mstart, mend)) => {
                positions.push((mstart, mend));
                if !all {
                    break;
                }
                // GNU's non-overlapping advancement exactly as gregexec
                // arranges — empty matches step one byte forward.
                cursor = if mend == mstart { mstart + 1 } else { mend };
            }
        }
    }
    if !all && value {
        // do_grepraw's single-match value lattice: no match (or an empty
        // one) answers the text under invert and raw(0) otherwise.
        return Ok(match positions.first() {
            Some(&(mstart, mend)) if mend > mstart => {
                if invert {
                    let mut bytes = text[..mstart].to_vec();
                    bytes.extend_from_slice(&text[mend..]);
                    raw_result(heap, &bytes)
                } else {
                    raw_result(heap, &text[mstart..mend])
                }
            }
            _ if invert => raw_result(heap, &text),
            _ => heap.alloc(RObject::Raw(Vec::new())),
        });
    }
    if value {
        // all=TRUE value lattice: a list of the matched pieces, or under
        // invert the nmatches + 1 pieces between them.
        let mut items = Vec::with_capacity(positions.len() + 1);
        let mut inv_start = 0usize;
        for &(mstart, mend) in &positions {
            if invert {
                items.push(raw_result(heap, &text[inv_start..mstart]));
                inv_start = mend;
            } else {
                items.push(raw_result(heap, &text[mstart..mend]));
            }
        }
        if invert {
            items.push(raw_result(heap, &text[inv_start..]));
        }
        return Ok(heap.alloc(RObject::List(items)));
    }
    Ok(heap.alloc(RObject::Integer(
        positions.iter().map(|&(m, _)| (m + 1) as i32).collect(),
    )))
}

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

fn match_positions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    global: bool,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 6, &roots)?;
    let pattern = regex_scalar_operand(heap, interner, operands[0], "pattern", caller_env)?;
    if pattern == "\0NA" {
        return Err(EvalError::TypeError("invalid 'pattern' argument").into());
    }
    let texts = regex_subjects(heap, interner, operands[1]);
    let ignore = gnu_boolean_scalar(heap, interner, operands[2])?;
    let perl = gnu_boolean_scalar(heap, interner, operands[3])?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[4])?;
    let bytes = gnu_boolean_scalar(heap, interner, operands[5])?;
    let label = if bytes {
        Some("bytes")
    } else if pattern.is_ascii() && texts.iter().all(|s| s.is_ascii()) {
        Some("chars")
    } else {
        None
    };
    let pattern = regex_text(&pattern, bytes);
    regex_workspace_guard(&pattern)?;
    let compiled = if perl && !fixed {
        Some(compile_perl_with_report(
            heap, interner, &pattern, ignore, caller_env,
        )?)
    } else {
        None
    };
    // GNU validates and reports the user's original bytes; case folding is a
    // compilation convenience after diagnostics, never part of the message.
    let original_pattern = pattern.clone();
    let pattern = if ignore && !perl && !fixed {
        pattern.to_lowercase().into()
    } else {
        pattern
    };
    if !fixed && !perl {
        validate_tre_pattern(heap, interner, &original_pattern, caller_env)?;
    }
    let posix = (!fixed && !perl)
        .then(|| r_core::regex::SessionPattern::search(heap, &pattern))
        .transpose()?;
    let groups: Vec<_> = compiled
        .iter()
        .flat_map(|r| {
            r.capture_names()
                .skip(1)
                .map(|n| n.unwrap_or("").to_owned())
        })
        .collect();
    let mut rows = MatchRows::default();
    let mut results = Vec::new();
    for (element, original) in texts.into_iter().enumerate() {
        let missing = original == "\0NA";
        if !missing {
            let text = regex_text(&original, bytes);
            let text = if ignore && !perl && !fixed {
                text.to_lowercase().into()
            } else {
                text
            };
            let offsets: Vec<_> = text
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .collect();
            let chars: Vec<_> = if posix.is_some() {
                text.chars().collect()
            } else {
                Vec::new()
            };
            let position = |i: usize| offsets.partition_point(|&b| b < i);
            let start_rows = rows.positions.len();
            let mut cursor = 0;
            if global && pattern.is_empty() && (fixed || perl) {
                // GNU's empty fixed/Perl fast paths advance one input byte.
                for i in 0..original.len().max(1) {
                    let pos = if !bytes && perl && !fixed {
                        position(i)
                    } else {
                        i
                    };
                    rows.push(pos as i32 + 1, 0);
                }
            } else {
                while cursor < text.len() || (!global && cursor == 0) {
                    let span = if let Some(re) = &compiled {
                        let caps = re.reported(
                            text.as_ref(),
                            cursor,
                            element,
                            heap,
                            interner,
                            caller_env,
                        )?;
                        let Some(caps) = caps else { break };
                        for g in 1..=groups.len() {
                            rows.captures.push(caps.get(g).map_or((0, 0), |m| {
                                (
                                    (position(m.start()) + 1) as i32,
                                    (position(m.end()) - position(m.start())) as i32,
                                )
                            }));
                        }
                        caps.get(0).map(|m| (m.start(), m.end()))
                    } else if let Some(re) = &posix {
                        re.find(&chars, position(cursor))
                            .map(|(a, b)| (offsets[a], offsets[b]))
                    } else {
                        text[cursor..]
                            .find(pattern.as_ref())
                            .map(|a| (cursor + a, cursor + a + pattern.len()))
                    };
                    let Some((a, b)) = span else { break };
                    rows.push(position(a) as i32 + 1, (position(b) - position(a)) as i32);
                    if !global {
                        break;
                    }
                    if a != b {
                        cursor = b
                    } else if let Some(next) = offsets.get(position(b) + 1) {
                        cursor = *next
                    } else {
                        break;
                    }
                }
            }
            if rows.positions.len() == start_rows {
                rows.push(-1, -1);
                rows.captures
                    .extend(std::iter::repeat_n((-1, -1), groups.len()));
            }
        } else {
            let na = r_core::object::NA_INTEGER;
            rows.push(na, na);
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
        Ok(heap.alloc(RObject::List(results)))
    } else {
        rows.into_value(heap, interner, &groups, label)
    }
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
    let texts: Vec<String> = regex_subjects(heap, interner, operands[1])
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
    if !fixed && let Err(error) = r_core::regex::validate_posix_ere(&pattern) {
        return Err(EvalError::Condition(format!("regcomp error: '{}'", error.reason())).into());
    }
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
    // POSIX capture positions are a leftmost-longest property, not merely a
    // leftmost-first search artifact. Use the capture-instrumented POSIX
    // engine for the syntax it implements; the fancy engine remains the
    // compatibility fallback for TRE extensions and for defensive matcher
    // state overflow.
    let posix = (!fixed
        && r_core::regex::capture_engine_supports(&pattern)
        && !(use_bytes_flag0 && !all_ascii))
        .then(|| r_core::regex::SessionPattern::captures(heap, &pattern))
        .transpose()?;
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
        // Normalize both engines to byte-offset capture spans. The POSIX
        // matcher reports character positions; the byte prefix table is the
        // exact inverse in either reporting mode.
        let mut capture_spans: Option<Vec<Option<(usize, usize)>>> = None;
        let mut use_fancy = posix.is_none();
        if let Some(re) = &posix {
            match re.find_captures(&chars, 0) {
                Ok(Some(found)) => {
                    let mut spans = Vec::with_capacity(found.captures.len());
                    for span in found.captures {
                        spans.push(span.map(|(start, end)| (byte_prefix[start], byte_prefix[end])));
                    }
                    capture_spans = Some(spans);
                }
                Ok(None) => {}
                Err(_) => use_fancy = true,
            }
        }
        if use_fancy {
            capture_spans = compiled
                .as_ref()
                .and_then(|re| re.captures(text).ok().flatten())
                .map(|caps| {
                    (0..caps.len())
                        .map(|g| caps.get(g).map(|m| (m.start(), m.end())))
                        .collect()
                });
        }
        let group_count = capture_spans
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
        let (pos, len, mut cap_starts, mut cap_lens) = match &capture_spans {
            Some(caps) => {
                let whole = caps.first().copied().flatten().unwrap_or((0, 0));
                let (pos, len) = convert(whole.0, whole.1);
                let mut cs: Vec<i32> = Vec::new();
                let mut cl: Vec<i32> = Vec::new();
                for g in 1..=group_count {
                    match caps.get(g).copied().flatten() {
                        Some((start, end)) => {
                            let (gp, gl) = convert(start, end);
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

fn regex_scalar_operand_id(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    label: &str,
    caller_env: ValueId,
) -> Result<r_core::intern::InternedStr, RSignal> {
    let (first, multiple) = match heap.object(value) {
        Some(RObject::String(vals)) if !vals.is_empty() => (vals[0], vals.len() > 1),
        _ => return Err(EvalError::Condition(format!("invalid '{label}' argument")).into()),
    };
    if multiple {
        signal_warning(
            heap,
            interner,
            &format!("argument '{label}' has length > 1 and only the first element will be used"),
            caller_env,
        )?;
    }
    Ok(first)
}

pub(super) fn bytes_as_regex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn bytes_regex_is_literal(bytes: &[u8]) -> bool {
    !bytes.iter().any(|b| b".^$*+?()[]{}|\\".contains(b))
}

fn escape_literal_bytes_regex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &b in bytes {
        if b".^$*+?()[]{}|\\".contains(&b) {
            out.push('\\');
        }
        out.push(char::from(b));
    }
    out
}

fn mapped_index(mapped: &str, byte_pos: usize) -> usize {
    mapped[..byte_pos].chars().count()
}

fn expand_perl_replacement_bytes(
    replacement: &[u8],
    subject: &[u8],
    mapped: &str,
    caps: &PerlCaptures<'_>,
    out: &mut Vec<u8>,
) {
    let mut mode = None;
    let mut index = 0;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            break;
        };
        index += 1;
        match escaped {
            b'U' | b'L' => mode = Some(escaped),
            b'E' => mode = None,
            d @ b'1'..=b'9' => {
                if let Some(group) = caps.get((d - b'0') as usize) {
                    let start = mapped_index(mapped, group.start());
                    let end = mapped_index(mapped, group.end());
                    let capture = &subject[start..end];
                    match mode {
                        Some(b'U') => out.extend(capture.iter().map(u8::to_ascii_uppercase)),
                        Some(b'L') => out.extend(capture.iter().map(u8::to_ascii_lowercase)),
                        _ => out.extend_from_slice(capture),
                    }
                }
            }
            // PCRE's replacement adjuster copies any other escaped byte
            // verbatim and drops a terminal backslash.
            other => out.push(other),
        }
    }
}

fn expand_tre_replacement_bytes(
    replacement: &[u8],
    subject: &[u8],
    captures: &[Option<(usize, usize)>],
    out: &mut Vec<u8>,
) {
    let mut index = 0usize;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            break;
        };
        index += 1;
        match escaped {
            d @ b'1'..=b'9' => {
                if let Some(Some((start, end))) = captures.get((d - b'0') as usize) {
                    out.extend_from_slice(&subject[*start..*end]);
                }
            }
            // TRE's replacement adjuster copies every non-digit escape
            // verbatim; a terminal backslash drops away.
            other => out.push(other),
        }
    }
}

/// Byte-oriented POSIX substitution. Mapping every native byte to the
/// same-numbered scalar makes the pure-Rust POSIX engine's character
/// positions coincide exactly with byte positions, so invalid native bytes
/// never pass through UTF-8 lossy decoding. This is GNU's useBytes lattice
/// for the ERE subset the tagged-NFA capture engine implements.
fn posix_bytes_substitute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern_bytes: &[u8],
    replacement_id: r_core::intern::InternedStr,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let pattern_text = bytes_as_regex_text(pattern_bytes);
    let regex = r_core::regex::SessionPattern::captures(heap, &pattern_text)?;
    let replacement = interner.string_bytes(replacement_id).to_vec();
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for &original in originals {
        let subject = interner.string_bytes(original).to_vec();
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let mapped: Vec<char> = subject.iter().map(|&byte| char::from(byte)).collect();
        let mut result = Vec::with_capacity(subject.len());
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            let Some(found) = regex.find_captures(&mapped, cursor).map_err(|_| {
                EvalError::Condition("regular expression is too complex".to_string())
            })?
            else {
                break;
            };
            let start = found.start;
            let end = found.end;
            if replacement_missing {
                missing = true;
                break;
            }
            result.extend_from_slice(&subject[copied..start]);
            if last_end != Some(end) {
                expand_tre_replacement_bytes(&replacement, &subject, &found.captures, &mut result);
                last_end = Some(end);
            }
            copied = end;
            if op == SUB_FN {
                break;
            }
            if copied >= subject.len() {
                break;
            }
            if start == end {
                // GNU's empty-match loop emits the byte at the empty match
                // verbatim before searching again after it.
                result.push(subject[copied]);
                copied += 1;
            }
            cursor = copied;
        }
        result.extend_from_slice(&subject[copied.min(subject.len())..]);
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            interner.intern_bytes_marked(&result, r_core::intern::EncMark::Unknown)
        });
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum BytesReplacementMode {
    Perl,
    Tre,
    Fixed,
}

fn regex_bytes_substitute(
    context: (&mut Heap, ValueId),
    interner: &mut SymbolInterner,
    re: &PerlRegex,
    replacement_id: r_core::intern::InternedStr,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
    replacement_mode: BytesReplacementMode,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let replacement = interner.string_bytes(replacement_id).to_vec();
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for (element, &original) in originals.iter().enumerate() {
        let subject = interner.string_bytes(original).to_vec();
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let mapped = bytes_as_regex_text(&subject);
        let mut result = Vec::with_capacity(subject.len());
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            let Some(caps) =
                re.reported(&mapped, cursor, element, context.0, interner, context.1)?
            else {
                break;
            };
            let m = caps.get(0).unwrap();
            let start = mapped_index(&mapped, m.start());
            let end = mapped_index(&mapped, m.end());
            if Some(end) != last_end {
                if replacement_missing {
                    missing = true;
                    break;
                }
                result.extend_from_slice(&subject[copied..start]);
                match replacement_mode {
                    BytesReplacementMode::Perl => expand_perl_replacement_bytes(
                        &replacement,
                        &subject,
                        &mapped,
                        &caps,
                        &mut result,
                    ),
                    BytesReplacementMode::Tre => {
                        // GNU's byte-oriented ERE adjuster expands only
                        // numeric backreferences; every other escaped byte is
                        // copied verbatim and never enters PCRE's \U/\L case
                        // lattice. Translate the fancy engine's UTF-8 byte
                        // offsets in the one-char-per-input-byte mapping back
                        // to subject byte positions.
                        let captures: Vec<Option<(usize, usize)>> = (0..caps.len())
                            .map(|group| {
                                caps.get(group).map(|capture| {
                                    (
                                        mapped_index(&mapped, capture.start()),
                                        mapped_index(&mapped, capture.end()),
                                    )
                                })
                            })
                            .collect();
                        expand_tre_replacement_bytes(
                            &replacement,
                            &subject,
                            &captures,
                            &mut result,
                        );
                    }
                    // fixed=TRUE substitution copies the replacement as a
                    // literal string; backslashes have no adjuster meaning.
                    BytesReplacementMode::Fixed => result.extend_from_slice(&replacement),
                }
                copied = end;
                last_end = Some(end);
                if op == SUB_FN {
                    break;
                }
            }
            if m.start() != m.end() {
                cursor = m.end();
            } else if let Some(ch) = mapped[m.end()..].chars().next() {
                cursor = m.end() + ch.len_utf8();
            } else {
                break;
            }
        }
        result.extend_from_slice(&subject[copied..]);
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            // useBytes substitution answers in the native/unknown byte
            // encoding even when the result happens to be valid UTF-8.
            interner.intern_bytes_marked(&result, r_core::intern::EncMark::Unknown)
        });
    }
    Ok(out)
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
            // A literal '[' inside a POSIX bracket expression does not
            // begin a nested class. Keep the Rust parser from interpreting
            // it as one and losing submatch captures during substitution.
            if ch == '[' && !matches!(chars.peek(), Some(':' | '.' | '=')) {
                out.push('\\');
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
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 7, &roots)?;
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let (ignore_case, perl) = fixed_flags(heap, interner, caller_env, fixed, ignore_case, perl)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    let replacement_id =
        regex_scalar_operand_id(heap, interner, operands[1], "replacement", caller_env)?;
    let pattern_raw = interner.utf8_text(pattern_id).into_owned();
    let replacement = interner.utf8_text(replacement_id).into_owned();
    let pattern = if ignore_case && !perl {
        if use_bytes {
            pattern_raw.to_ascii_lowercase()
        } else {
            pattern_raw.to_lowercase()
        }
    } else {
        pattern_raw.clone()
    };
    if !fixed {
        regex_workspace_guard(&pattern)?;
    }
    let originals = regex_subject_ids(heap, operands[2]).to_vec();
    let texts = regex_subjects(heap, interner, operands[2]);
    if pattern_raw == "\0NA" {
        let sentinel = interner.intern_string("\0NA");
        let value = heap.alloc(RObject::String(vec![sentinel; texts.len()]));
        // Even the early NA-pattern exit passes through GNU's exit_gsub
        // attribute duplication, so names/dim/class metadata survive the
        // all-missing answer.
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    // GNU validates an empty fixed pattern before allocating the answer,
    // so even character(0) input and an NA replacement raise the same
    // zero-length error rather than propagating their usual lattice.
    if fixed && pattern_raw.is_empty() {
        return Err(EvalError::Condition("zero-length pattern".to_string()).into());
    }
    // GNU's useBytes lattice scans native bytes rather than translating
    // the subject through UTF-8. Literal fixed patterns — and regexes with
    // no ERE metacharacters, whose meaning is exactly the same literal —
    // can use the byte-mapped regex backend without changing the match
    // lattice. Invalid native bytes therefore survive substitution
    // byte-for-byte instead of becoming U+FFFD.
    if use_bytes && !perl {
        let pattern_bytes = interner.string_bytes(pattern_id).to_vec();
        let literal_regex = if fixed {
            Some(escape_literal_bytes_regex(&pattern_bytes))
        } else if bytes_regex_is_literal(&pattern_bytes) {
            Some(bytes_as_regex_text(&pattern_bytes))
        } else {
            None
        };
        if let Some(regex_text) = literal_regex {
            let re = compile_perl(&regex_text, ignore_case)?;
            let mode = if fixed {
                BytesReplacementMode::Fixed
            } else {
                BytesReplacementMode::Tre
            };
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                replacement_id,
                &originals,
                op,
                mode,
            )?;
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        // Anchored/repeated EREs such as summary.data.frame's `^ +` are
        // not literals, yet GNU still scans them byte-wise under useBytes.
        // The tagged-NFA POSIX engine covers that lattice directly in the
        // byte-mapped coordinate system. Case-folded matching remains on
        // the older path until its ASCII-only folding lattice is ported.
        if !fixed && !ignore_case {
            let regex_text = bytes_as_regex_text(&pattern_bytes);
            validate_tre_pattern(heap, interner, &regex_text, caller_env)?;
            if r_core::regex::capture_engine_supports(&regex_text) {
                let out = posix_bytes_substitute(
                    heap,
                    interner,
                    &pattern_bytes,
                    replacement_id,
                    &originals,
                    op,
                )?;
                let value = heap.alloc(RObject::String(out));
                copy_shallow_attributes(heap, operands[2], value);
                return Ok(value);
            }
        }
    }
    if perl && !fixed {
        if use_bytes {
            let pattern_bytes = interner.string_bytes(pattern_id).to_vec();
            let regex_text = bytes_as_regex_text(&pattern_bytes);
            let re =
                compile_perl_with_report(heap, interner, &regex_text, ignore_case, caller_env)?;
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                replacement_id,
                &originals,
                op,
                BytesReplacementMode::Perl,
            )?;
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        let re = compile_perl_with_report(heap, interner, &pattern_raw, ignore_case, caller_env)?;
        let mut out = Vec::with_capacity(texts.len());
        for (element, (text, original)) in texts.iter().zip(&originals).enumerate() {
            if text == "\0NA" {
                out.push(interner.intern_string(text));
                continue;
            }
            let mut result = String::new();
            let mut copied = 0;
            let mut cursor = 0;
            let mut last_end = None;
            let mut missing = false;
            while cursor <= text.len() {
                let Some(caps) =
                    re.reported(text.as_str(), cursor, element, heap, interner, caller_env)?
                else {
                    break;
                };
                let m = caps.get(0).unwrap();
                if Some(m.end()) != last_end {
                    if replacement == "\0NA" {
                        missing = true;
                        break;
                    }
                    result.push_str(&text[copied..m.start()]);
                    let mut mode = None;
                    let mut chars = replacement.chars();
                    while let Some(c) = chars.next() {
                        if c != '\\' {
                            result.push(c);
                            continue;
                        }
                        match chars.next() {
                            Some(c @ ('U' | 'L')) => mode = Some(c),
                            Some('E') => mode = None,
                            Some(d @ '1'..='9') => {
                                if let Some(group) = caps.get(d.to_digit(10).unwrap() as usize) {
                                    match mode {
                                        Some('U') => {
                                            if use_bytes {
                                                result.extend(
                                                    group
                                                        .as_str()
                                                        .chars()
                                                        .map(|c| c.to_ascii_uppercase()),
                                                );
                                            } else {
                                                result.extend(
                                                    group.as_str().chars().map(
                                                        r_core::unicode_case::simple_uppercase,
                                                    ),
                                                );
                                            }
                                        }
                                        Some('L') => {
                                            if use_bytes {
                                                result.extend(
                                                    group
                                                        .as_str()
                                                        .chars()
                                                        .map(|c| c.to_ascii_lowercase()),
                                                );
                                            } else {
                                                result.extend(
                                                    group.as_str().chars().map(
                                                        r_core::unicode_case::simple_lowercase,
                                                    ),
                                                );
                                            }
                                        }
                                        _ => result.push_str(group.as_str()),
                                    }
                                }
                            }
                            Some(c) => result.push(c),
                            None => break,
                        }
                    }
                    copied = m.end();
                    last_end = Some(m.end());
                    if op == SUB_FN {
                        break;
                    }
                }
                if m.start() != m.end() {
                    cursor = m.end()
                } else if let Some(ch) = text[m.end()..].chars().next() {
                    cursor = m.end() + ch.len_utf8()
                } else {
                    break;
                }
            }
            result.push_str(&text[copied..]);
            out.push(if missing {
                interner.intern_string("\0NA")
            } else if last_end.is_none() {
                *original
            } else {
                interner.intern_string(&result)
            });
        }
        let value = heap.alloc(RObject::String(out));
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    if !fixed {
        validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
    }
    let replacement_is_na = replacement == "\0NA";
    // Keep the full subject for every search. Starting a new regular
    // expression on each suffix would make ^ match after the first hit.
    // POSIX alternatives compete for the longest match at the first
    // matching position. Keep the tagged engine's capture boundaries for
    // replacement references, including when the prefix is multibyte.
    let alternatives =
        !fixed && pattern.contains('|') && r_core::regex::capture_engine_supports(&pattern);
    let ascii_fold = ignore_case && use_bytes;
    let fancy = if fixed || alternatives {
        None
    } else {
        let source = translate_posix_classes(if ascii_fold { &pattern } else { &pattern_raw });
        let mut builder = fancy_regex::RegexBuilder::new(&source);
        builder.case_insensitive(ignore_case && !use_bytes);
        builder.build().ok()
    };
    let fallback = (!fixed && fancy.is_none())
        .then(|| {
            if alternatives {
                r_core::regex::SessionPattern::captures(heap, &pattern)
            } else {
                r_core::regex::SessionPattern::search(heap, &pattern)
            }
        })
        .transpose()?;
    let mut out = Vec::with_capacity(originals.len());
    for (text, original) in texts.iter().zip(originals) {
        if text == "\0NA" {
            out.push(original);
            continue;
        }
        let folded;
        let hay = if ascii_fold {
            folded = text.to_ascii_lowercase();
            folded.as_str()
        } else {
            text.as_str()
        };
        let mapped = fallback.as_ref().map(|_| {
            // Fold one scalar at a time to keep capture offsets in the
            // original string even when full lowercasing would expand it.
            let chars: Vec<char> = if ignore_case && !ascii_fold {
                hay.chars()
                    .map(|c| c.to_lowercase().next().unwrap_or(c))
                    .collect()
            } else {
                hay.chars().collect()
            };
            let mut offsets: Vec<usize> = hay.char_indices().map(|(i, _)| i).collect();
            offsets.push(hay.len());
            (chars, offsets)
        });
        let mut result = Vec::new();
        let mut cursor = 0usize;
        let mut last_end = None;
        while cursor <= text.len() {
            if cursor.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let mut captures = [None; 10];
            let (start, end) = if let Some(re) = &fancy {
                let Some(found) = re.captures_from_pos(hay, cursor).map_err(|_| {
                    EvalError::Condition("regular expression is too complex".into())
                })?
                else {
                    break;
                };
                for (i, slot) in captures.iter_mut().enumerate().take(found.len()) {
                    *slot = found.get(i).map(|m| (m.start(), m.end()));
                }
                let Some(bounds) = captures[0] else {
                    break;
                };
                bounds
            } else if let (Some(re), Some((chars, offsets))) = (&fallback, &mapped) {
                let from = offsets.partition_point(|&x| x < cursor);
                let (start, end) = if alternatives {
                    let Some(found) = re
                        .find_captures(chars, from)
                        .map_err(|_| EvalError::TypeError("regular expression is too complex"))?
                    else {
                        break;
                    };
                    for (slot, span) in captures.iter_mut().zip(found.captures) {
                        *slot = span.map(|(a, b)| (offsets[a], offsets[b]));
                    }
                    (found.start, found.end)
                } else if let Some(bounds) = re.find(chars, from) {
                    bounds
                } else {
                    break;
                };
                (offsets[start], offsets[end])
            } else {
                let Some(pos) = hay[cursor..].find(&pattern_raw) else {
                    break;
                };
                (cursor + pos, cursor + pos + pattern_raw.len())
            };
            result.extend_from_slice(&text.as_bytes()[cursor..start]);
            // GNU suppresses a second replacement for an empty match
            // immediately after a nonempty match, but still advances.
            if last_end != Some(end) {
                last_end = Some(end);
                if replacement_is_na {
                    break;
                }
                if fixed {
                    result.extend_from_slice(replacement.as_bytes());
                } else {
                    expand_tre_replacement_bytes(
                        replacement.as_bytes(),
                        text.as_bytes(),
                        &captures,
                        &mut result,
                    );
                }
            }
            cursor = end;
            if op == SUB_FN || cursor == text.len() {
                break;
            }
            if start == end
                && let Some(ch) = text[cursor..].chars().next()
            {
                let next = cursor + ch.len_utf8();
                result.extend_from_slice(&text.as_bytes()[cursor..next]);
                cursor = next;
            }
        }
        out.push(if last_end.is_none() {
            original
        } else if replacement_is_na {
            interner.intern_string("\0NA")
        } else {
            result.extend_from_slice(&text.as_bytes()[cursor..]);
            interner.intern_bytes(&result)
        });
    }
    let value = heap.alloc(RObject::String(out));
    copy_shallow_attributes(heap, operands[2], value);
    Ok(value)
}

fn agrep_buffer<T>(heap: &Heap, len: usize) -> Result<Vec<T>, EvalError> {
    heap.check_allocation(len, size_of::<T>())?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok(buffer)
}

fn reserve_agrep_match<T>(
    heap: &Heap,
    buffer: &mut Vec<T>,
    limit: usize,
    bytes_per_match: usize,
) -> Result<(), EvalError> {
    if buffer.len() == buffer.capacity() {
        let capacity = buffer.len().saturating_mul(2).max(1).min(limit);
        heap.check_allocation(capacity, bytes_per_match)?;
        buffer
            .try_reserve_exact(capacity - buffer.len())
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    }
    Ok(())
}

pub(super) fn agrep_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // base/grep.R matches the public formals and expands named costs and
    // bounds. Each operand can invoke R (including a collection) on force.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 8, &roots)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    // agrep.c takes the first logical value and applies the per-flag
    // default to NA, including fixed = TRUE.
    let flag = |slot: usize, default| {
        let value = operands[slot];
        match heap.object(value) {
            Some(RObject::String(strings)) => {
                strings
                    .first()
                    .and_then(|s| match interner.string_text(*s) {
                        "T" | "TRUE" | "True" | "true" => Some(true),
                        "F" | "FALSE" | "False" | "false" => Some(false),
                        _ => None,
                    })
            }
            _ => first_as_logical(heap, value)
                .filter(|n| *n != r_core::object::NA_INTEGER)
                .map(|n| n != 0),
        }
        .unwrap_or(default)
    };
    let ignore_case = flag(2, false);
    let value_form = flag(3, false);
    let fixed = flag(7, true);
    let Some(RObject::String(texts)) = heap.object(operands[1]) else {
        return Err(EvalError::TypeError("invalid 'x' argument").into());
    };
    let use_bytes = flag(6, false)
        || std::iter::once(&pattern_id)
            .chain(texts)
            .any(|&id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes);
    if interner.string_bytes(pattern_id) == b"\0NA" {
        // GNU returns integer NA even for agrepl when the pattern is missing.
        if !value_form {
            let mut missing = agrep_buffer(heap, texts.len())?;
            missing.resize(texts.len(), r_core::object::NA_INTEGER);
            return Ok(heap.alloc(RObject::Integer(missing)));
        }
        heap.check_allocation(texts.len(), 8)?;
        let mut missing = agrep_buffer(heap, texts.len())?;
        missing.resize(texts.len(), pattern_id);
        let out = roots.protect(heap.alloc(RObject::String(missing)));
        return if let Some(names) = get_attrib(heap, interner, operands[1], "names") {
            heap.check_allocation(vector_length(heap, out).unwrap_or(0), 8)?;
            copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)
        } else {
            Ok(out)
        };
    }
    let costs = match heap.object(operands[4]) {
        Some(RObject::Integer(v)) if v.len() == 3 && v.iter().all(|&n| n >= 0) => {
            [v[0] as u32, v[1] as u32, v[2] as u32]
        }
        _ => return Err(EvalError::TypeError("invalid 'costs' argument").into()),
    };
    if vector_length(heap, operands[5]) != Some(5) {
        return Err(EvalError::TypeError("invalid 'bounds' argument").into());
    }
    let bounds = reals_of_value(heap, operands[5])?
        .try_into()
        .map_err(|_| EvalError::TypeError("invalid 'bounds' argument"))?;
    use r_core::intern::EncMark;
    use r_core::regex::ApproxPattern;
    ApproxPattern::check_encoded_size(
        interner.string_bytes(pattern_id).len(),
        use_bytes || interner.enc_mark(pattern_id) == EncMark::Latin1,
    )
    .map_err(EvalError::TypeError)?;
    let names = if id != AGREPL && value_form {
        get_attrib(heap, interner, operands[1], "names").map(|value| regex_subject_ids(heap, value))
    } else {
        None
    };
    let decode = |id| {
        let bytes = interner.string_bytes(id);
        if use_bytes {
            heap.check_allocation(bytes.len(), 2)?;
            Ok::<_, EvalError>(std::borrow::Cow::Owned(bytes_as_regex_text(bytes)))
        } else {
            if interner.enc_mark(id) == EncMark::Latin1 {
                // Undefined CP1252 bytes become four ASCII characters: <xx>.
                heap.check_allocation(bytes.len(), 4)?;
            }
            Ok(interner.utf8_text(id))
        }
    };
    let pattern = decode(pattern_id)?;
    let mut matcher = ApproxPattern::new(&pattern, fixed, ignore_case, costs, bounds)
        .map_err(EvalError::Condition)?;
    let exact = if matcher.needs_exact_captures() {
        Some(compile_perl(&pattern, ignore_case)?)
    } else {
        None
    };
    // Return indices directly, or retain the selected string IDs alongside
    // their optional names. No intermediate Vec<usize> or second scan.
    let values = value_form && id != AGREPL;
    let mut integers = agrep_buffer(heap, if id == AGREPL { texts.len() } else { 0 })?;
    let mut strings = Vec::new();
    let mut kept_names = Vec::new();
    // Runtime::payload_estimate charges eight bytes per character element.
    let string_bytes = if names.is_some() { 16 } else { 8 };
    for (i, &text) in texts.iter().enumerate() {
        heap.check_numerical_limits()?;
        let bytes = interner.string_bytes(text);
        let matched = if bytes == b"\0NA" {
            false
        } else if let Some(regex) = &exact {
            regex
                .is_match(&decode(text)?)
                .map_err(|error| EvalError::Condition(error.to_string()))?
        } else if use_bytes {
            matcher
                .is_match_bytes(bytes)
                .map_err(EvalError::TypeError)?
        } else {
            matcher
                .is_match(&decode(text)?)
                .map_err(EvalError::TypeError)?
        };
        if id == AGREPL {
            integers.push(i32::from(matched));
        } else if matched && values {
            reserve_agrep_match(heap, &mut strings, texts.len(), string_bytes)?;
            strings.push(text);
            if let Some(name) = names.and_then(|n| n.get(i)) {
                reserve_agrep_match(heap, &mut kept_names, texts.len(), string_bytes)?;
                kept_names.push(*name);
            }
        } else if matched {
            reserve_agrep_match(heap, &mut integers, texts.len(), size_of::<i32>())?;
            integers.push(
                i32::try_from(i + 1)
                    .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?,
            );
        }
    }
    let has_names = names.is_some();
    if id == AGREPL {
        return Ok(heap.alloc(RObject::Logical(integers)));
    }
    if !values {
        return Ok(heap.alloc(RObject::Integer(integers)));
    }
    let out = roots.protect(heap.alloc(RObject::String(strings)));
    if has_names {
        let kept = roots.protect(heap.alloc(RObject::String(kept_names)));
        heap.check_allocation(vector_length(heap, out).unwrap_or(0), 8)?;
        return copy_with_attrib(heap, interner, out, "names", kept).map_err(RSignal::from);
    }
    Ok(out)
}
