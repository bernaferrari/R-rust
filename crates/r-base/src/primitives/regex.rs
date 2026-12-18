use super::*;
mod admission;
mod perl_dialect;
use admission::{BuildError, Delegate};
use perl_dialect::control::RunError;

use r_core::heap::WorkspaceCharge;
use r_core::intern::InternedStr;

// heap::payload_estimate counts R string elements as eight bytes, even
// when their temporary InternedStr IDs occupy four. Admission must cover
// the published payload before crossing the allocation boundary.
const STRING_ELEMENT_BYTES: usize = 8;

/// The owner stays live across nested calls and GC. At publication the
/// caller drops the ticket immediately before transferring the Vec to R.
pub(super) fn workspace_vec<T>(
    heap: &mut Heap,
    count: usize,
) -> Result<(Vec<T>, WorkspaceCharge), EvalError> {
    let charge = heap.reserve_workspace(count.saturating_mul(size_of::<T>()))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok((values, charge))
}

pub(super) fn subject_snapshot(
    heap: &mut Heap,
    x: ValueId,
) -> Result<(Vec<InternedStr>, WorkspaceCharge), EvalError> {
    let (mut values, charge) = workspace_vec(heap, regex_subject_ids(heap, x).len())?;
    values.extend_from_slice(regex_subject_ids(heap, x));
    Ok((values, charge))
}

pub(super) fn wide_chars(
    heap: &mut Heap,
    text: &str,
) -> Result<(Vec<char>, WorkspaceCharge), EvalError> {
    let (mut values, charge) = workspace_vec(heap, text.chars().count())?;
    values.extend(text.chars());
    Ok((values, charge))
}

/// This attribute helper copies the vector payload. Account for the
/// complete old and new payloads before cloning either result type.
fn result_attribute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    name: &str,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    match heap.object(target) {
        Some(body @ (RObject::Integer(_) | RObject::String(_))) => {
            heap.check_allocation(r_core::heap::payload_estimate(body), 1)?
        }
        _ => return Err(EvalError::TypeError("invalid regex result")),
    }
    copy_with_attrib(heap, interner, target, name, value)
}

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
    match r_core::regex::SessionPattern::validate(heap, pattern)? {
        Ok(_) => Ok(()),
        Err(error) => Err(report_tre_compile_error(
            heap, interner, pattern, error, caller_env,
        )),
    }
}

/// Compiled Perl matcher plus the startup-verb match-time arrangement that
/// fancy-regex cannot encode in the pattern itself.
type GroupMap = std::rc::Rc<perl_dialect::layout::Groups>;

struct Backend {
    groups: Option<GroupMap>,
    regex: Delegate,
    control: Option<CompiledControl>,
    not_empty_atstart: bool,
}

struct CompiledControl {
    probes: Vec<Delegate>,
    _probes: WorkspaceCharge,
    actions: Vec<perl_dialect::FlatControlAction>,
}

impl Backend {
    fn wrap<'t>(&self, caps: fancy_regex::Captures<'t, str>) -> PerlCaptures<'t> {
        PerlCaptures::Backend(caps, self.groups.clone())
    }

    /// Probe the interior byte only at its requested position. If that
    /// fails, dropping the proxy restores the original lookbehind context
    /// for matches at later character boundaries.
    fn at_continuation<'t>(
        &self,
        proxy: &'t str,
        text: &'t str,
        at: usize,
    ) -> fancy_regex::Result<(Option<PerlCaptures<'t>>, bool)> {
        let input = fancy_regex::RegexInput::new(proxy)
            .from_pos(at)
            .anchored(true);
        if let Some(current) = self.regex.captures_input(input)?
            && (!self.not_empty_atstart || current.get(0).is_some_and(|m| m.start() != m.end()))
        {
            return Ok((Some(self.wrap(current)), true));
        }
        let next = self.regex.captures_from_pos(text, at)?;
        Ok((next.map(|caps| self.wrap(caps)), false))
    }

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
    text: &'t [u8],
    start: usize,
    end: usize,
}

impl PerlMatch<'_> {
    pub(super) fn start(&self) -> usize {
        self.start
    }
    pub(super) fn end(&self) -> usize {
        self.end
    }
}

enum PerlCaptures<'t> {
    Backend(fancy_regex::Captures<'t, str>, Option<GroupMap>),
    Control(&'t str, perl_dialect::control::Captures),
}

impl<'t> PerlCaptures<'t> {
    fn get(&self, group: usize) -> Option<PerlMatch<'t>> {
        match self {
            Self::Backend(caps, groups) => {
                let m = if let Some(groups) = groups {
                    groups
                        .slots
                        .get(group)?
                        .iter()
                        .filter_map(|&i| caps.get(i))
                        .max_by_key(|m| m.end())?
                } else {
                    caps.get(group)?
                };
                Some(PerlMatch {
                    text: m.as_str().as_bytes(),
                    start: m.start(),
                    end: m.end(),
                })
            }
            Self::Control(text, spans) => {
                let &(start, end) = spans.get(group)?;
                Some(PerlMatch {
                    text: text.as_bytes().get(start..end)?,
                    start,
                    end,
                })
            }
        }
    }
    fn len(&self) -> usize {
        match self {
            Self::Backend(caps, groups) => groups
                .as_ref()
                .map_or_else(|| caps.len(), |map| map.slots.len()),
            Self::Control(_, spans) => spans.len(),
        }
    }
}

impl PerlRegex {
    fn captures_from_pos<'t>(
        &self,
        heap: &mut Heap,
        text: &'t str,
        pos: usize,
    ) -> Result<Option<PerlCaptures<'t>>, RunError> {
        match &self.0 {
            Engine::Backend(re) => re
                .captures_from_pos(text, pos)
                .map(|c| c.map(|caps| re.wrap(caps)))
                .map_err(|e| RunError::Session(EvalError::Condition(e.to_string()))),
            Engine::Control(re) => re
                .run_from(heap, text, pos, 0)
                .map(|c| c.map(|spans| PerlCaptures::Control(text, spans))),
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
        match self.captures_from_pos(heap, text, pos) {
            Ok(m) => Ok(m),
            Err(RunError::Limit(err)) => {
                signal_warning(
                    heap,
                    interner,
                    &format!("PCRE error\n\t'{err}'\n\tfor element {}", element + 1),
                    env,
                )?;
                Ok(None)
            }
            Err(RunError::Session(err)) => Err(err.into()),
        }
    }

    /// GNU starts each strsplit search on a fresh suffix. The VM keeps
    /// the original valid string and uses a byte offset as its origin.
    pub(super) fn split_code_units(
        &self,
        text: &str,
        element: usize,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        env: ValueId,
    ) -> Result<Option<Vec<r_core::intern::InternedStr>>, RSignal> {
        let Engine::Control(program) = &self.0 else {
            return Ok(None);
        };
        if !program.code_units {
            return Ok(None);
        }
        let mut ids = Vec::new();
        let mut charge = None;
        let mut cursor = 0;
        while cursor < text.len() {
            if ids.len().is_multiple_of(512) {
                heap.check_numerical_limits()?
            }
            let found = match program.run_from(heap, text, cursor, cursor) {
                Ok(found) => found,
                Err(RunError::Session(err)) => return Err(err.into()),
                Err(RunError::Limit(err)) => {
                    signal_warning(
                        heap,
                        interner,
                        &format!("PCRE error\n\t'{err}'\n\tfor element {}", element + 1),
                        env,
                    )?;
                    None
                }
            };
            let (stop, next) = match found.as_ref().and_then(|spans| spans.first()).copied() {
                Some((_, end)) if end == cursor => {
                    let end = text.ceil_char_boundary(cursor + 1);
                    (end, end)
                }
                Some(pair) => pair,
                None => (text.len(), text.len()),
            };
            let piece = text
                .as_bytes()
                .get(cursor..stop)
                .ok_or(EvalError::TypeError("invalid match offsets"))?;
            if next <= cursor || next > text.len() {
                return Err(EvalError::TypeError("invalid match offsets").into());
            }
            let length = ids.len() + 1;
            MatchRows::grow(heap, &mut ids, &mut charge, length)?;
            ids.push(interner.intern_bytes_marked_checked(
                heap,
                piece,
                r_core::intern::EncMark::Utf8,
                0,
            )?);
            cursor = next;
        }
        drop(charge);
        heap.check_allocation(ids.len(), STRING_ELEMENT_BYTES)?;
        Ok(Some(ids))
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
    fn is_match(&self, heap: &mut Heap, text: &str) -> Result<bool, EvalError> {
        self.captures_from_pos(heap, text, 0)
            .map(|m| m.is_some())
            .map_err(|err| match err {
                RunError::Session(error) => error,
                RunError::Limit(reason) => EvalError::Condition(reason.into()),
            })
    }
    fn capture_names(&self) -> Box<dyn Iterator<Item = Option<&str>> + '_> {
        match &self.0 {
            Engine::Backend(re) => {
                if let Some(groups) = &re.groups {
                    Box::new(groups.names.iter().map(Option::as_deref))
                } else {
                    Box::new(re.regex.capture_names())
                }
            }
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
    use_bytes: bool,
    caller_env: ValueId,
) -> Result<PerlRegex, RSignal> {
    regex_workspace_guard(pattern)?;
    let diagnostic = {
        let _scan = perl_dialect::layout::reserve_scan(heap, pattern, false)?;
        perl_dialect::diagnose(pattern, !use_bytes)
    };
    if let Some((reason, offset)) = diagnostic {
        let at = pattern.get(offset..).unwrap_or("");
        let warning = format!("PCRE pattern compilation error\n\t'{reason}'\n\tat '{at}'");
        signal_warning(heap, interner, &warning, caller_env)?;
        return Err(EvalError::Condition(format!("invalid regular expression '{pattern}'")).into());
    }
    compile_perl(heap, pattern, ignore_case, use_bytes)
}

pub(super) fn compile_perl(
    heap: &mut Heap,
    pattern: &str,
    ignore_case: bool,
    use_bytes: bool,
) -> Result<PerlRegex, RSignal> {
    let mode = if !use_bytes {
        perl_dialect::Mode::Unicode
    } else if cfg!(target_os = "macos")
        && heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8
    {
        perl_dialect::Mode::DarwinBytes
    } else {
        perl_dialect::Mode::Bytes
    };
    regex_workspace_guard(pattern)?;
    let invalid = || EvalError::Condition(format!("invalid regular expression '{pattern}'"));
    let _scan = admission::scan(heap, pattern)?;
    let rewritten = perl_dialect::rewrite_controls(pattern);
    if perl_dialect::needs_vm_features(pattern, ignore_case)
        || ((rewritten.is_none() || pattern.contains("(*LIMIT_"))
            && perl_dialect::needs_program(pattern, ignore_case))
    {
        let program = perl_dialect::control::Program::compile(heap, pattern, ignore_case, mode)
            .map_err(|e| e.diagnostic(invalid))?;
        return Ok(PerlRegex(Engine::Control(Box::new(program))));
    }
    let rewritten_source = rewritten
        .as_ref()
        .map_or(pattern, |rewrite| rewrite.source.as_str());
    let prepare_source = |heap: &mut Heap, source: &str| {
        perl_dialect::prepare(heap, source, ignore_case, mode).map_err(|e| e.diagnostic(invalid))
    };
    let grouped = match perl_dialect::layout::groups(heap, rewritten_source, ignore_case, invalid) {
        Ok(grouped) => grouped,
        Err(EvalError::Condition(_)) => {
            // Recursive subroutines or subroutines with internal capture reads
            // cannot be statically inlined; fall back to the iterative VM.
            let program = perl_dialect::control::Program::compile(heap, pattern, ignore_case, mode)
                .map_err(|e| e.diagnostic(invalid))?;
            return Ok(PerlRegex(Engine::Control(Box::new(program))));
        }
        Err(other) => return Err(other.into()),
    };
    let (source, _source_charge) = prepare_source(
        heap,
        grouped
            .as_ref()
            .map_or(rewritten_source, |mapped| mapped.source.as_str()),
    )?;
    let groups = grouped.map(|mapped| mapped.groups);
    let not_empty = perl_dialect::not_empty(pattern);
    let control = if let Some(rewrite) = rewritten {
        if rewrite.actions.is_empty() {
            None
        } else {
            let (mut probes, _probes) = workspace_vec(heap, rewrite.probes.len())?;
            for probe in &rewrite.probes {
                let (probe_source, _probe_charge) = prepare_source(heap, probe)?;
                probes.push(
                    Delegate::build(heap, &probe_source, ignore_case, false)?
                        .map_err(|_| invalid())?,
                );
            }
            Some(CompiledControl {
                probes,
                _probes,
                actions: rewrite.actions,
            })
        }
    } else {
        None
    };
    let built = match Delegate::build(heap, &source, ignore_case, not_empty)? {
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
            Delegate::build(heap, &format!("{source}(*FAIL)"), ignore_case, false)?
        }
        result => result,
    };
    built
        .map(|regex| {
            PerlRegex(Engine::Backend(Box::new(Backend {
                regex,
                groups,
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

fn regex_subject_ids(heap: &Heap, value: ValueId) -> &[r_core::intern::InternedStr] {
    match heap.object(value) {
        Some(RObject::String(ids)) => ids,
        _ => &[],
    }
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
    let (subjects, _subject_charge) = subject_snapshot(heap, x_arg)?;

    // GNU's NA-pattern lattice: grep/grepl answer one missing value per
    // input element regardless of mode; value=TRUE is a character missing
    // vector rather than a selection.
    if interner.string_bytes(pattern_id) == b"\0NA" {
        heap.check_allocation(
            subjects.len(),
            if value_mode && !logical {
                STRING_ELEMENT_BYTES
            } else {
                size_of::<i32>()
            },
        )?;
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
                return result_attribute(heap, interner, out, "names", names)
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
            && tre_wide_substitution(interner, id, native)
                .is_some_and(|mode| wide || matches!(mode, WideSubstitution::Utf8))
    };
    if invalid(interner, pattern_id) {
        if wide {
            invalid_wide_input(heap, interner, pattern_id, caller_env)?;
        }
        return Err(EvalError::Condition(format!("regular expression is {reason}")).into());
    }
    // Without a marked argument or multibyte locale, GNU calls
    // tre_regcompb/tre_regexecb on the original native bytes.
    let tre_bytes = !fixed && !perl && !wide;
    let (pattern, _pattern_charge) =
        position_text(heap, interner, pattern_id, use_bytes || tre_bytes)?;
    let has_refs = if !fixed && !perl {
        regex_workspace_guard(&pattern)?;
        validate_tre_pattern(heap, interner, &pattern, caller_env)?;
        matches!(
            r_core::regex::SessionPattern::validate(heap, &pattern)?,
            Ok(true)
        )
    } else {
        false
    };
    let mut backrefs = has_refs
        .then(|| r_core::regex::BackrefPattern::new(heap, &pattern, ignore_case, wide))
        .transpose()?;
    let extensions = !fixed
        && !perl
        && !has_refs
        && !r_core::regex::SessionPattern::supports_captures(heap, &pattern)?;
    let extended = if extensions {
        let _expanded = admission::scan(heap, &pattern)?;
        Delegate::build(
            heap,
            &r_core::regex::expand_posix_classes(&pattern),
            ignore_case,
            false,
        )?
        .ok()
    } else {
        None
    };
    let posix = (!fixed && !perl && !has_refs && extended.is_none())
        .then(|| r_core::regex::SessionPattern::search_with_case(heap, &pattern, ignore_case))
        .transpose()?;
    let compiled = if perl && !fixed {
        let pcre_bytes = use_bytes
            || (pattern.is_ascii()
                && subjects
                    .iter()
                    .all(|&id| interner.string_bytes(id).is_ascii()));
        Some(compile_perl_with_report(
            heap,
            interner,
            &pattern,
            ignore_case,
            pcre_bytes,
            caller_env,
        )?)
    } else {
        None
    };
    let mut warnings = 0;
    let (mut matches, match_charge) = workspace_vec::<i32>(heap, subjects.len())?;
    for (i, &id) in subjects.iter().enumerate() {
        if i.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        if invalid(interner, id) {
            if wide {
                invalid_wide_input(heap, interner, id, caller_env)?;
            }
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is {reason}", i + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            matches.push(0);
            continue;
        }
        if interner.string_bytes(id) == b"\0NA" {
            matches.push(i32::from(invert));
            continue;
        }
        let (haystack, _haystack_charge) =
            position_text(heap, interner, id, use_bytes || tre_bytes)?;
        let found = if fixed {
            haystack.contains(&pattern)
        } else if let Some(re) = &compiled {
            re.reported(&haystack, 0, i, heap, interner, caller_env)?
                .is_some()
        } else if let Some(re) = &mut backrefs {
            let (chars, _chars) = wide_chars(heap, &haystack)?;
            re.find(heap, &chars, 0)?.is_some()
        } else if let Some(re) = &extended {
            re.find(&haystack).ok().flatten().is_some()
        } else {
            let (chars, _chars) = wide_chars(heap, &haystack)?;
            posix
                .as_ref()
                .is_some_and(|re| re.find(&chars, 0).is_some())
        };
        matches.push(i32::from(found != invert));
    }
    if logical {
        drop(match_charge);
        return Ok(heap.alloc(RObject::Logical(matches)));
    }
    // Compact the mask into one-based indices in its existing backing
    // storage. No second subject-sized Vec or string conversion is needed.
    let mut count = 0;
    for i in 0..matches.len() {
        if matches[i] != 0 {
            matches[count] = i32::try_from(i + 1)
                .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?;
            count += 1;
        }
    }
    matches.truncate(count);
    if !value_mode {
        drop(match_charge);
        return Ok(heap.alloc(RObject::Integer(matches)));
    }
    let (mut out, charge) = workspace_vec(heap, count)?;
    out.extend(matches.iter().map(|&i| subjects[i as usize - 1]));
    drop(charge);
    heap.check_allocation(out.len(), STRING_ELEMENT_BYTES)?;
    let result = roots.protect(heap.alloc(RObject::String(out)));
    if let Some(names) = get_attrib(heap, interner, x_arg, "names")
        && !regex_subject_ids(heap, names).is_empty()
    {
        let (mut selected, charge) = workspace_vec(heap, count)?;
        let input = regex_subject_ids(heap, names);
        let empty = interner.intern_string("");
        selected.extend(
            matches
                .iter()
                .map(|&i| input.get(i as usize - 1).copied().unwrap_or(empty)),
        );
        drop(charge);
        heap.check_allocation(selected.len(), STRING_ELEMENT_BYTES)?;
        let selected = roots.protect(heap.alloc(RObject::String(selected)));
        return result_attribute(heap, interner, result, "names", selected).map_err(RSignal::from);
    }
    Ok(result)
}

/// grep.c selects a single encoding for the pattern and the entire
/// subject vector. Never pass byte-marked strings through a lossy UTF-8
/// conversion. A mapped scalar represents exactly one original byte.
struct PositionInputs {
    _pattern_charge: WorkspaceCharge,
    _subject_charge: WorkspaceCharge,
    pattern: String,
    subjects: Vec<r_core::intern::InternedStr>,
    bytes: bool,
    wide: bool,
    label: Option<&'static str>,
}

// GNU grep rejects a failed wtransChar2 conversion with a diagnostic,
// whereas agrep uses wtransChar and matches its byte substitutions.
enum WideSubstitution {
    Ascii,
    Utf8,
}

impl WideSubstitution {
    fn render(self, raw: &[u8]) -> String {
        match self {
            Self::Ascii => {
                let mut out = String::new();
                strings::visit_ascii_as_utf8(raw, |piece| {
                    out.extend(piece.iter().copied().map(char::from));
                    true
                });
                out
            }
            Self::Utf8 => strings::utf8_byte_substitute(raw),
        }
    }
}

fn tre_wide_substitution(
    names: &SymbolInterner,
    id: r_core::intern::InternedStr,
    native: r_core::locale::NativeEncoding,
) -> Option<WideSubstitution> {
    use r_core::{intern::EncMark, locale::NativeEncoding};
    match (names.enc_mark(id), native) {
        (EncMark::Unknown, NativeEncoding::Ascii) if !names.string_bytes(id).is_ascii() => {
            Some(WideSubstitution::Ascii)
        }
        (EncMark::Utf8, _) | (EncMark::Unknown, NativeEncoding::Utf8)
            if !names.string_is_valid_utf8(id) =>
        {
            Some(WideSubstitution::Utf8)
        }
        _ => None,
    }
}

pub(super) fn invalid_wide_input(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: r_core::intern::InternedStr,
    env: ValueId,
) -> Result<bool, RSignal> {
    let Some(substitute) = tre_wide_substitution(names, id, heap.io.native_encoding) else {
        return Ok(false);
    };
    translation_warning(heap, names, id, substitute, "' to a wide string", env)?;
    Ok(true)
}

// sysutils.c uses a 256-byte diagnostic buffer. Never render the entire
// failing subject just to display the prefix. The extra byte distinguishes
// exactly 255 bytes from a truncated message.
fn translation_warning(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: r_core::InternedStr,
    substitute: WideSubstitution,
    target: &str,
    env: ValueId,
) -> Result<(), RSignal> {
    let raw = names.string_bytes(id);
    let mut buffer = [0u8; 256];
    let mut used = 0;
    let mut emit = |chunk: &[u8]| {
        let n = chunk.len().min(buffer.len() - used);
        buffer[used..used + n].copy_from_slice(&chunk[..n]);
        used += n;
        used < buffer.len()
    };
    match substitute {
        WideSubstitution::Ascii => strings::visit_ascii_as_utf8(raw, &mut emit),
        WideSubstitution::Utf8 => {
            for chunk in raw.utf8_chunks() {
                if heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii {
                    // reEnc3 converts one unrepresentable wide code unit
                    // to a dot per byte of the source wchar_t.
                    for ch in chunk.valid().chars() {
                        let keep = if ch.is_ascii() {
                            emit(&[ch as u8])
                        } else {
                            emit(b"....")
                        };
                        if !keep {
                            break;
                        }
                    }
                } else if !emit(chunk.valid().as_bytes()) {
                    break;
                }
                strings::visit_ascii_as_utf8(chunk.invalid(), &mut emit);
                if !emit(&[]) {
                    break;
                }
            }
        }
    }
    let shown = if used == buffer.len() {
        let n = r_core::diagnostic::mbcs_truncate_tail_len(&buffer[..252]);
        buffer[n..n + 3].copy_from_slice(b"...");
        &buffer[..n + 3]
    } else {
        &buffer[..used]
    };
    let shown = std::str::from_utf8(shown)
        .map_err(|_| EvalError::TypeError("invalid translation diagnostic"))?;
    let warning =
        r_core::diagnostic::checked_message(heap, ["unable to translate '", shown, target])?;
    let _message = heap.reserve_diagnostic(warning.capacity())?;
    signal_warning(heap, names, &warning, env)
}

pub(super) fn position_text(
    heap: &mut Heap,
    names: &SymbolInterner,
    id: InternedStr,
    bytes: bool,
) -> Result<(String, WorkspaceCharge), EvalError> {
    let raw = names.string_bytes(id);
    if bytes {
        let len = raw
            .len()
            .saturating_add(raw.iter().filter(|b| !b.is_ascii()).count());
        let charge = heap.reserve_workspace(len)?;
        let mut text = String::new();
        text.try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        text.extend(raw.iter().copied().map(char::from));
        return Ok((text, charge));
    }
    if names.enc_mark(id) == r_core::intern::EncMark::Latin1 {
        // The Windows-1252 compatibility translation emits at most four
        // bytes per input byte, with geometric String growth.
        let peak = heap.reserve_workspace(raw.len().saturating_mul(12).max(8))?;
        let text = names.utf8_text(id).into_owned();
        drop(peak);
        let charge = heap.reserve_workspace(text.capacity())?;
        return Ok((text, charge));
    }
    let text = names.string_text(id);
    let charge = heap.reserve_workspace(text.len())?;
    Ok((text.to_owned(), charge))
}

fn position_inputs(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    pattern: ValueId,
    subjects: ValueId,
    bytes: bool,
    tre: bool,
    env: ValueId,
) -> Result<PositionInputs, RSignal> {
    let pattern = regex_scalar_operand_id(heap, names, pattern, "pattern", env)?;
    if names.string_bytes(pattern) == b"\0NA" {
        return Err(EvalError::TypeError("invalid 'pattern' argument").into());
    }
    let ids = regex_subject_ids(heap, subjects);
    heap.check_allocation(ids.len(), size_of::<r_core::intern::InternedStr>())?;
    let mut all = std::iter::once(&pattern).chain(ids);
    let bytes = bytes
        || all
            .clone()
            .any(|&id| names.enc_mark(id) == r_core::intern::EncMark::Bytes);
    // An unmarked single-byte locale also uses byte-sized matching units.
    // Keep index.type and useBytes tied to the original input contract.
    let native = heap.io.native_encoding;
    let wide = tre
        && !bytes
        && (native == r_core::locale::NativeEncoding::Utf8
            || all.clone().any(|&id| {
                names.enc_mark(id) == r_core::intern::EncMark::Utf8
                    || (native != r_core::locale::NativeEncoding::Latin1
                        && names.enc_mark(id) == r_core::intern::EncMark::Latin1)
            }));
    let label = if bytes {
        Some("bytes")
    } else if all.all(|&id| names.string_bytes(id).is_ascii()) {
        Some("chars")
    } else {
        None
    };
    if wide && invalid_wide_input(heap, names, pattern, env)? {
        return Err(EvalError::TypeError("regular expression is invalid").into());
    }
    let bytes = bytes || tre && !wide;
    let (pattern, _pattern_charge) = position_text(heap, names, pattern, bytes)?;
    regex_workspace_guard(&pattern)?;
    let (subjects, _subject_charge) = subject_snapshot(heap, subjects)?;
    Ok(PositionInputs {
        pattern,
        subjects,
        _pattern_charge,
        _subject_charge,
        bytes,
        wide,
        label,
    })
}

#[derive(Default)]
struct MatchRows {
    positions: Vec<i32>,
    lengths: Vec<i32>,
    captures: Vec<(i32, i32)>,
    position_charge: Option<r_core::heap::DiagnosticCharge>,
    length_charge: Option<r_core::heap::DiagnosticCharge>,
    capture_charge: Option<r_core::heap::DiagnosticCharge>,
}

/// Borrow each split field directly from the current subject. Only byte
/// mode needs scratch storage to reverse the one-byte-to-one-scalar map.
#[derive(Default)]
pub(super) struct SplitPieces {
    ids: Vec<InternedStr>,
    charge: Option<WorkspaceCharge>,
}

impl SplitPieces {
    pub(super) fn push(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        piece: &str,
        bytes: bool,
        mark: r_core::intern::EncMark,
    ) -> Result<(), EvalError> {
        if self.ids.len().is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let length = self.ids.len() + 1;
        MatchRows::grow(heap, &mut self.ids, &mut self.charge, length)?;
        let id = if bytes && !piece.is_ascii() {
            let (mut raw, _charge) = workspace_vec(heap, piece.chars().count())?;
            raw.extend(piece.chars().map(|c| c as u8));
            names.intern_bytes_marked_checked(heap, &raw, mark, 0)?
        } else {
            names.intern_bytes_marked_checked(heap, piece.as_bytes(), mark, 0)?
        };
        self.ids.push(id);
        Ok(())
    }

    pub(super) fn finish(self, heap: &mut Heap) -> Result<Vec<InternedStr>, EvalError> {
        drop(self.charge);
        heap.check_allocation(self.ids.len(), STRING_ELEMENT_BYTES)?;
        Ok(self.ids)
    }
}

impl MatchRows {
    // Admit the replacement alongside the old buffer. Keep each charge
    // until its vector is dropped or moves into the R heap.
    fn grow<T>(
        heap: &mut Heap,
        buffer: &mut Vec<T>,
        charge: &mut Option<r_core::heap::DiagnosticCharge>,
        required: usize,
    ) -> Result<(), EvalError> {
        if required > buffer.capacity() {
            let capacity = required.max(buffer.capacity().saturating_mul(2));
            let ticket = heap.reserve_workspace(capacity.saturating_mul(size_of::<T>()))?;
            let mut next = Vec::new();
            next.try_reserve_exact(capacity)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            next.append(buffer);
            *buffer = next;
            *charge = Some(ticket);
        }
        Ok(())
    }

    fn reserve(&mut self, heap: &mut Heap, count: usize, groups: usize) -> Result<(), EvalError> {
        let cells = count
            .checked_mul(groups)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        Self::grow(heap, &mut self.positions, &mut self.position_charge, count)?;
        Self::grow(heap, &mut self.lengths, &mut self.length_charge, count)?;
        Self::grow(heap, &mut self.captures, &mut self.capture_charge, cells)
    }

    fn push(
        &mut self,
        heap: &mut Heap,
        position: i32,
        len: i32,
        groups: usize,
    ) -> Result<(), EvalError> {
        self.reserve(heap, self.positions.len() + 1, groups)?;
        self.positions.push(position);
        self.lengths.push(len);
        Ok(())
    }

    fn into_value(
        self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        group_names: &[&str],
        index_type: Option<&str>,
    ) -> EvalResult {
        let n = self.positions.len();
        drop(self.position_charge);
        let start = heap.alloc(RObject::Integer(self.positions));
        drop(self.length_charge);
        let len = heap.alloc(RObject::Integer(self.lengths));
        let mut result = result_attribute(heap, interner, start, "match.length", len)?;
        if let Some(label) = index_type {
            heap.check_allocation(1, STRING_ELEMENT_BYTES)?;
            let index = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
            result = result_attribute(heap, interner, result, "index.type", index)?;
            heap.check_allocation(1, size_of::<i32>())?;
            let bytes = heap.alloc(RObject::Logical(vec![1]));
            result = result_attribute(heap, interner, result, "useBytes", bytes)?;
        }
        let g = group_names.len();
        if g > 0 {
            let charge = heap.reserve_workspace(g.saturating_mul(STRING_ELEMENT_BYTES))?;
            let mut ids = Vec::with_capacity(g);
            for name in group_names {
                ids.push(interner.intern_bytes_marked_checked(
                    heap,
                    name.as_bytes(),
                    r_core::intern::EncMark::Unknown,
                    0,
                )?);
            }
            drop(charge);
            let names = heap.alloc(RObject::String(ids));
            heap.check_allocation(2, size_of::<i32>() + size_of::<ValueId>())?;
            let dim = heap.alloc(RObject::Integer(vec![n as i32, g as i32]));
            let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, names]));
            for (which, name) in ["capture.start", "capture.length"].into_iter().enumerate() {
                // The row-major pairs stay live until both column-major
                // matrices have been published. The second overlaps the first.
                let cells = n
                    .checked_mul(g)
                    .ok_or(EvalError::TypeError("allocation is too large"))?;
                heap.check_allocation(cells, size_of::<i32>())?;
                let mut values = Vec::new();
                values
                    .try_reserve_exact(cells)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                for col in 0..g {
                    for row in 0..n {
                        let (pos, len) = self.captures[row * g + col];
                        values.push(if which == 0 { pos } else { len });
                    }
                }
                let matrix = heap.alloc(RObject::Integer(values));
                let matrix = result_attribute(heap, interner, matrix, "dim", dim)?;
                let matrix = result_attribute(heap, interner, matrix, "dimnames", dimnames)?;
                result = result_attribute(heap, interner, result, name, matrix)?;
            }
            result = result_attribute(heap, interner, result, "capture.names", names)?;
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
    let roots = heap.eval.eval_roots.frame();
    let mut operands = [ValueId::NIL; 8];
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
        let evaluated = roots.protect(eval(heap, interner, car, caller_env)?);
        let forced = force_if_promise(heap, interner, evaluated)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name)),
            _ => None,
        };
        let slot = match tag_name {
            Some(tagged) => names.iter().position(|n| *n == tagged),
            None => {
                let pos = positional;
                positional += 1;
                (pos < 8).then_some(pos)
            }
        };
        if let Some(idx) = slot {
            operands[idx] = roots.protect(forced);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    fn bytes<'a>(heap: &'a Heap, interner: &'a SymbolInterner, v: ValueId) -> Option<&'a [u8]> {
        match heap.object(v) {
            Some(RObject::Raw(raw)) => Some(raw),
            Some(RObject::String(ids)) => Some(interner.string_text(*ids.first()?).as_bytes()),
            _ => None,
        }
    }
    let mut snapshot = |v, error| -> Result<_, EvalError> {
        let length = bytes(heap, interner, v)
            .ok_or(EvalError::TypeError(error))?
            .len();
        let (mut raw, charge) = workspace_vec(heap, length)?;
        raw.extend_from_slice(bytes(heap, interner, v).ok_or(EvalError::TypeError(error))?);
        Ok((raw, charge))
    };
    let (pattern, _pattern_charge) = snapshot(operands[0], "invalid 'pattern' argument")?;
    let (text, _text_charge) = snapshot(operands[1], "invalid 'text' argument")?;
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
    let offset = int_scalar(heap, operands[2]);
    let ignore_case = bool_scalar(heap, operands[3], false);
    let fixed = bool_scalar(heap, operands[4], false);
    let value = bool_scalar(heap, operands[5], false);
    let all = bool_scalar(heap, operands[6], false);
    let invert = bool_scalar(heap, operands[7], false);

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
    if offset as usize > text.len() {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if fixed && pattern.is_empty() {
        return Ok(heap.alloc(match (value, all) {
            (true, true) => RObject::List(Vec::new()),
            (true, false) => RObject::Raw(Vec::new()),
            _ => RObject::Integer(Vec::new()),
        }));
    }
    let regex = if fixed {
        None
    } else {
        let len = pattern
            .len()
            .saturating_add(pattern.iter().filter(|b| !b.is_ascii()).count());
        let _wide_pattern = heap.reserve_workspace(len)?;
        let mut source = String::new();
        source
            .try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        source.extend(pattern.iter().copied().map(char::from));
        validate_tre_pattern(heap, interner, &source, caller_env)?;
        let re = r_core::regex::SessionPattern::search_with_case(heap, &source, ignore_case)?;
        let (mut chars, charge) = workspace_vec(heap, text.len())?;
        chars.extend(text.iter().copied().map(char::from));
        Some((re, chars, charge))
    };

    // Raw data maps one byte to one search unit. Only value extraction
    // needs end offsets. Position-only searches retain the final vector.
    let mut starts = Vec::new();
    let mut spans = Vec::new();
    let mut charge = None;
    let mut cursor = offset as usize - 1;
    while cursor <= text.len() {
        if (starts.len() + spans.len()).is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let found = if let Some((re, chars, _)) = &regex {
            re.find(chars, cursor)
        } else {
            while pattern.len() <= text.len() - cursor && !text[cursor..].starts_with(&pattern) {
                cursor += 1;
                if cursor.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
            }
            (pattern.len() <= text.len() - cursor).then(|| (cursor, cursor + pattern.len()))
        };
        let Some((start, end)) = found else { break };
        if value {
            let count = spans.len() + 1;
            MatchRows::grow(heap, &mut spans, &mut charge, count)?;
            spans.push((start, end));
        } else {
            let count = starts.len() + 1;
            MatchRows::grow(heap, &mut starts, &mut charge, count)?;
            starts.push(
                i32::try_from(start + 1)
                    .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?,
            );
        }
        if !all {
            break;
        }
        cursor = if end == start { start + 1 } else { end };
    }
    drop(regex);
    if !value {
        drop(charge);
        return Ok(heap.alloc(RObject::Integer(starts)));
    }

    fn raw_result(heap: &mut Heap, first: &[u8], second: &[u8]) -> EvalResult {
        let (mut bytes, charge) = workspace_vec(heap, first.len().saturating_add(second.len()))?;
        bytes.extend_from_slice(first);
        bytes.extend_from_slice(second);
        drop(charge);
        Ok(heap.alloc(RObject::Raw(bytes)))
    }

    // With no matches the fixed inverse is the original raw vector,
    // while the ERE inverse with all=TRUE wraps it in a one-item list.
    if !all || (fixed && invert && spans.is_empty()) {
        return match spans.first() {
            Some(&(start, end)) if end > start => {
                if invert {
                    raw_result(heap, &text[..start], &text[end..])
                } else {
                    raw_result(heap, &text[start..end], &[])
                }
            }
            _ if invert => raw_result(heap, &text, &[]),
            _ => Ok(heap.alloc(RObject::Raw(Vec::new()))),
        };
    }
    let count = spans.len() + usize::from(invert);
    if heap
        .limits
        .node_cap
        .is_some_and(|cap| count.saturating_add(1) > cap.saturating_sub(heap.live_count()))
    {
        return Err(EvalError::TypeError("arena node limit exceeded").into());
    }
    let (mut items, items_charge) = workspace_vec(heap, count)?;
    // The spans do not overlap. Preflight the whole result before
    // publishing any raw pieces into the arena.
    let matched: usize = spans.iter().map(|&(start, end)| end - start).sum();
    heap.check_allocation(
        if invert {
            text.len() - matched
        } else {
            matched
        },
        1,
    )?;
    let mut previous = 0;
    for (index, (start, end)) in spans.into_iter().enumerate() {
        if index.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let piece = if invert {
            &text[previous..start]
        } else {
            &text[start..end]
        };
        items.push(raw_result(heap, piece, &[])?);
        previous = end;
    }
    if invert {
        items.push(raw_result(heap, &text[previous..], &[])?);
    }
    drop(items_charge);
    Ok(heap.alloc(RObject::List(items)))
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

/// regexec(pattern, text) — the list form of regexpr: one integer vector
/// per text element, each carrying match.length/index.type/useBytes
/// attributes exactly as GNU.
pub fn regexec_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 5, &roots)?;
    // Unlike regexpr, do_regexec treats NA logical controls as false.
    let flag = |arg| {
        !matches!(
            coercion::scalar_as_logical(heap, interner, arg),
            0 | r_core::object::NA_INTEGER
        )
    };
    let ignore = flag(operands[2]);
    let fixed = flag(operands[3]);
    let bytes = flag(operands[4]);
    let (ignore, _) = fixed_flags(heap, interner, caller_env, fixed, ignore, false)?;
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
        !fixed,
        caller_env,
    )?;
    if !fixed && let Err(error) = r_core::regex::SessionPattern::validate(heap, &pattern)? {
        return Err(EvalError::Condition(format!("regcomp error: '{}'", error.reason())).into());
    }
    let posix = (!fixed && r_core::regex::SessionPattern::supports_captures(heap, &pattern)?)
        .then(|| r_core::regex::SessionPattern::captures_with_case(heap, &pattern, ignore))
        .transpose()?;
    let mut compiled = None;
    let (mut entries, entry_charge) = workspace_vec(heap, subjects.len())?;
    for (element, id) in subjects.into_iter().enumerate() {
        if element.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        if wide && invalid_wide_input(heap, interner, id, caller_env)? {
            return Err(EvalError::Condition(format!(
                "input string {} is invalid in this locale",
                element + 1
            ))
            .into());
        }
        let mut rows = MatchRows::default();
        let missing = interner.string_bytes(id) == b"\0NA";
        if !missing {
            let (text, _text_charge) = position_text(heap, interner, id, bytes)?;
            // Each matcher reports in the units of the mapped subject.
            // Only the literal and extension paths return UTF-8 offsets.
            let span = |start: usize, end: usize| {
                (text[..start].chars().count(), text[..end].chars().count())
            };
            let mut push = |heap: &mut Heap, matched: Option<(usize, usize)>| {
                let (position, len) = matched.map_or((0, 0), |(start, end)| {
                    (start as i32 + 1, (end - start) as i32)
                });
                rows.push(heap, position, len, 0)
            };
            if fixed {
                if let Some(start) = text.find(&pattern) {
                    push(heap, Some(span(start, start + pattern.len())))?;
                }
            } else {
                let fallback = if let Some(re) = &posix {
                    let (chars, _chars) = wide_chars(heap, &text)?;
                    match re.find_captures(&chars, 0) {
                        Ok(Some(found)) => {
                            for capture in found.captures {
                                push(heap, capture)?;
                            }
                            false
                        }
                        Ok(None) => false,
                        Err(_) => true,
                    }
                } else {
                    true
                };
                if fallback {
                    let re = match &mut compiled {
                        Some(re) => re,
                        None => {
                            compiled.insert(Delegate::build(heap, &pattern, ignore, false)?.ok())
                        }
                    };
                    if let Some(caps) = re.as_ref().and_then(|r| r.captures(&text).ok().flatten()) {
                        for capture in caps.iter() {
                            push(heap, capture.map(|m| span(m.start(), m.end())))?;
                        }
                    }
                }
            }
        }
        if rows.positions.is_empty() {
            let value = if missing {
                r_core::object::NA_INTEGER
            } else {
                -1
            };
            rows.push(heap, value, value, 0)?;
        }
        entries.push(roots.protect(rows.into_value(
            heap,
            interner,
            &[],
            if missing { None } else { label },
        )?));
    }
    drop(entry_charge);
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

fn bytes_regex_is_literal(bytes: &[u8]) -> bool {
    !bytes.iter().any(|b| b".^$*+?()[]{}|\\".contains(b))
}

fn escape_literal_bytes_regex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        if b".^$*+?()[]{}|\\".contains(&b) {
            out.push('\\');
        }
        out.push(char::from(b));
    }
    out
}

/// One scalar in the mapped string represents one original byte. Captures
/// can precede or follow the match (lookaround), so a forward-only cursor
/// is insufficient. Store one count and a start-bit mask per 64 bytes.
struct ByteOffsets {
    blocks: Vec<(usize, u64)>,
    _charge: WorkspaceCharge,
}

impl ByteOffsets {
    fn new(heap: &mut Heap, mapped: &str, original_len: usize) -> Result<Self, EvalError> {
        let count = if mapped.len() == original_len {
            0 // ASCII offsets already coincide.
        } else {
            mapped.len().div_ceil(64)
        };
        let (mut blocks, charge) = workspace_vec(heap, count)?;
        let mut before = 0;
        for (index, chunk) in mapped.as_bytes().chunks(64).take(count).enumerate() {
            if index.is_multiple_of(512) {
                heap.check_numerical_limits()?;
            }
            let mut starts = 0u64;
            for (bit, &byte) in chunk.iter().enumerate() {
                if byte & 0xc0 != 0x80 {
                    starts |= 1 << bit;
                }
            }
            blocks.push((before, starts));
            before += starts.count_ones() as usize;
        }
        Ok(Self {
            blocks,
            _charge: charge,
        })
    }

    fn position(&self, offset: usize) -> usize {
        if offset == 0 || self.blocks.is_empty() {
            return offset;
        }
        // Look up the last byte of the prefix, including the case where
        // the subject ends exactly on a block boundary.
        let last = offset - 1;
        let (before, starts) = self.blocks[last / 64];
        before + (starts << (63 - last % 64)).count_ones() as usize
    }
}

fn byte_snapshot(
    heap: &mut Heap,
    interner: &SymbolInterner,
    id: InternedStr,
) -> Result<(Vec<u8>, WorkspaceCharge), EvalError> {
    let bytes = interner.string_bytes(id);
    let (mut out, charge) = workspace_vec(heap, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok((out, charge))
}

fn expand_perl_replacement_bytes(
    heap: &mut Heap,
    replacement: &[u8],
    subject: &[u8],
    offsets: &ByteOffsets,
    caps: &PerlCaptures<'_>,
    out: &mut ReplacementOutput,
) -> Result<(), EvalError> {
    let mut mode = None;
    let mut index = 0;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.append(heap, &[byte])?;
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
                    let start = offsets.position(group.start());
                    let end = offsets.position(group.end());
                    let capture = &subject[start..end];
                    let start = out.bytes.len();
                    out.append(heap, capture)?;
                    match mode {
                        Some(b'U') => out.bytes[start..].make_ascii_uppercase(),
                        Some(b'L') => out.bytes[start..].make_ascii_lowercase(),
                        _ => {}
                    }
                }
            }
            // PCRE's replacement adjuster copies any other escaped byte
            // verbatim and drops a terminal backslash.
            other => out.append(heap, &[other])?,
        }
    }
    Ok(())
}

fn expand_tre_replacement_bytes(
    heap: &mut Heap,
    replacement: &[u8],
    subject: &[u8],
    captures: &[Option<(usize, usize)>],
    out: &mut ReplacementOutput,
) -> Result<(), EvalError> {
    let mut index = 0usize;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.append(heap, &[byte])?;
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            break;
        };
        index += 1;
        match escaped {
            d @ b'1'..=b'9' => {
                if let Some(Some((start, end))) = captures.get((d - b'0') as usize) {
                    out.append(heap, &subject[*start..*end])?;
                }
            }
            // TRE's replacement adjuster copies every non-digit escape
            // verbatim; a terminal backslash drops away.
            other => out.append(heap, &[other])?,
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ByteReplacement {
    id: r_core::InternedStr,
    mark: r_core::intern::EncMark,
}

/// Byte-oriented POSIX substitution. Mapping every native byte to the
/// same-numbered scalar makes the pure-Rust POSIX engine's character
/// positions coincide exactly with byte positions, so invalid native bytes
/// never pass through UTF-8 lossy decoding. This is GNU's useBytes lattice
/// for the ERE subset the tagged-NFA capture engine implements.
fn posix_bytes_substitute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern_text: &str,
    ignore_case: bool,
    replacement_id: ByteReplacement,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let regex = r_core::regex::SessionPattern::captures_with_case(heap, pattern_text, ignore_case)?;
    let (replacement, _replacement) = byte_snapshot(heap, interner, replacement_id.id)?;
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for &original in originals {
        let (subject, _subject) = byte_snapshot(heap, interner, original)?;
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let (mut mapped, _mapped) = workspace_vec::<char>(heap, subject.len())?;
        mapped.extend(subject.iter().copied().map(char::from));
        let mut result = ReplacementOutput::default();
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            heap.check_numerical_limits()?;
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
            result.append(heap, &subject[copied..start])?;
            if last_end != Some(end) {
                expand_tre_replacement_bytes(
                    heap,
                    &replacement,
                    &subject,
                    &found.captures,
                    &mut result,
                )?;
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
                result.append(heap, &[subject[copied]])?;
                copied += 1;
            }
            cursor = copied;
        }
        result.append(heap, &subject[copied.min(subject.len())..])?;
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            result.store(heap, interner, replacement_id.mark)?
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

/// Replacement can leave an incomplete original scalar on either side
/// of a match. Retain the exact bytes until interning, checking growth
/// before allocation even for repeated capture expansion.
#[derive(Default)]
struct ReplacementOutput {
    bytes: Vec<u8>,
    charge: Option<WorkspaceCharge>,
}

impl ReplacementOutput {
    fn append(&mut self, heap: &mut Heap, bytes: &[u8]) -> Result<(), EvalError> {
        let n = self.bytes.len().saturating_add(bytes.len());
        if n > self.bytes.capacity() {
            heap.check_numerical_limits()?;
            MatchRows::grow(heap, &mut self.bytes, &mut self.charge, n.max(8))?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn store(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        mark: r_core::intern::EncMark,
    ) -> Result<InternedStr, EvalError> {
        // The temporary bytes are already charged. The interner takes
        // a separate ticket only when it creates a new retained value.
        interner.intern_bytes_marked_checked(heap, &self.bytes, mark, 0)
    }

    fn expand(
        &mut self,
        heap: &mut Heap,
        replacement: &str,
        caps: &PerlCaptures<'_>,
    ) -> Result<(), EvalError> {
        let mut mode = None;
        let mut chars = replacement.chars();
        while let Some(ch) = chars.next() {
            let ch = if ch == '\\' {
                match chars.next() {
                    Some(c @ ('U' | 'L')) => {
                        mode = Some(c);
                        continue;
                    }
                    Some('E') => {
                        mode = None;
                        continue;
                    }
                    Some(d @ '1'..='9') => {
                        if let Some(group) = caps.get(d as usize - '0' as usize) {
                            if let Some(case) = mode {
                                let Ok(text) = std::str::from_utf8(group.text) else {
                                    return Err(EvalError::ByteCondition(
                                        super::strings::casing_message(heap, group.text)?,
                                    ));
                                };
                                for c in text.chars() {
                                    let converted = if case == 'U' {
                                        r_core::unicode_case::simple_uppercase(c)
                                    } else {
                                        r_core::unicode_case::simple_lowercase(c)
                                    };
                                    self.append(
                                        heap,
                                        converted.encode_utf8(&mut [0; 4]).as_bytes(),
                                    )?;
                                }
                            } else {
                                self.append(heap, group.text)?;
                            }
                        }
                        continue;
                    }
                    Some(c) => c,
                    None => break,
                }
            } else {
                ch
            };
            self.append(heap, ch.encode_utf8(&mut [0; 4]).as_bytes())?;
        }
        Ok(())
    }
}

fn regex_bytes_substitute(
    context: (&mut Heap, ValueId),
    interner: &mut SymbolInterner,
    re: &PerlRegex,
    replacement_id: ByteReplacement,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
    replacement_mode: BytesReplacementMode,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let (heap, caller) = context;
    let (replacement, _replacement) = byte_snapshot(heap, interner, replacement_id.id)?;
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for (element, &original) in originals.iter().enumerate() {
        let (subject, _subject) = byte_snapshot(heap, interner, original)?;
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let (mapped, _mapped) = position_text(heap, interner, original, true)?;
        let mut index = None;
        let mut result = ReplacementOutput::default();
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            heap.check_numerical_limits()?;
            let Some(caps) = re.reported(&mapped, cursor, element, heap, interner, caller)? else {
                break;
            };
            let m = caps.get(0).unwrap();
            if Some(m.end()) != last_end {
                if replacement_missing {
                    missing = true;
                    break;
                }
                let offsets = match &index {
                    Some(offsets) => offsets,
                    None => index.insert(ByteOffsets::new(heap, &mapped, subject.len())?),
                };
                let start = offsets.position(m.start());
                result.append(heap, &subject[copied..start])?;
                match replacement_mode {
                    BytesReplacementMode::Perl => expand_perl_replacement_bytes(
                        heap,
                        &replacement,
                        &subject,
                        offsets,
                        &caps,
                        &mut result,
                    )?,
                    BytesReplacementMode::Tre => {
                        // GNU's byte-oriented ERE adjuster expands only
                        // numeric backreferences; every other escaped byte is
                        // copied verbatim and never enters PCRE's \U/\L case
                        // lattice. Translate the fancy engine's UTF-8 byte
                        // offsets in the one-char-per-input-byte mapping back
                        // to subject byte positions.
                        // Only numeric references from 1 to 9 are accepted.
                        let captures: [Option<(usize, usize)>; 10] = std::array::from_fn(|group| {
                            if group >= caps.len() {
                                return None;
                            }
                            caps.get(group).map(|capture| {
                                (
                                    offsets.position(capture.start()),
                                    offsets.position(capture.end()),
                                )
                            })
                        });
                        expand_tre_replacement_bytes(
                            heap,
                            &replacement,
                            &subject,
                            &captures,
                            &mut result,
                        )?;
                    }
                    // fixed=TRUE substitution copies the replacement as a
                    // literal string; backslashes have no adjuster meaning.
                    BytesReplacementMode::Fixed => result.append(heap, &replacement)?,
                }
                copied = offsets.position(m.end());
                last_end = Some(m.end());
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
        result.append(heap, &subject[copied..])?;
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            result.store(heap, interner, replacement_id.mark)?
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubstitutionEncoding {
    Bytes,
    Native,
    Utf8,
    Wide,
}

enum SubstitutionInput {
    Pattern,
    Replacement,
    Subject(usize),
}

impl SubstitutionEncoding {
    // Unlike grep, a failed translation in sub/gsub aborts the operation.
    // Pattern and replacement are checked before compilation. Subjects are
    // checked in order only after the regular expression compiled.
    fn validate(
        self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        id: r_core::InternedStr,
        input: SubstitutionInput,
        env: ValueId,
    ) -> Result<(), RSignal> {
        if self == Self::Bytes {
            return Ok(());
        }
        let Some(substitute) = tre_wide_substitution(names, id, heap.io.native_encoding) else {
            return Ok(());
        };
        let reason = match self {
            Self::Wide => {
                translation_warning(heap, names, id, substitute, "' to a wide string", env)?;
                "invalid"
            }
            Self::Utf8 => {
                if matches!(substitute, WideSubstitution::Ascii) {
                    translation_warning(heap, names, id, substitute, "' to UTF-8", env)?;
                }
                "invalid UTF-8"
            }
            Self::Native => "invalid in this locale",
            Self::Bytes => return Ok(()),
        };
        let message = match input {
            SubstitutionInput::Pattern => format!("'pattern' is {reason}"),
            SubstitutionInput::Replacement => format!("'replacement' is {reason}"),
            SubstitutionInput::Subject(i) => format!("input string {} is {reason}", i + 1),
        };
        Err(EvalError::Condition(message).into())
    }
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
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let subjects = regex_subject_ids(heap, operands[2]);
    heap.check_allocation(subjects.len(), STRING_ELEMENT_BYTES)?;
    if interner.string_bytes(pattern_id) == b"\0NA" {
        let value = heap.alloc(RObject::String(vec![pattern_id; subjects.len()]));
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    // GNU selects one encoding for pattern, replacement and all inputs.
    // Explicit byte matching preserves unmatched originals. A changed
    // result is marked as bytes only when some operand had that mark.
    let native = heap.io.native_encoding;
    let all = [pattern_id, replacement_id]
        .into_iter()
        .chain(subjects.iter().copied());
    let marked = all
        .clone()
        .any(|id| interner.enc_mark(id) == EncMark::Bytes);
    let ascii = all.clone().all(|id| interner.string_bytes(id).is_ascii());
    let utf8 = !fixed && native == NativeEncoding::Utf8
        || all.clone().any(|id| {
            interner.enc_mark(id) == EncMark::Utf8
                || (native != NativeEncoding::Latin1 && interner.enc_mark(id) == EncMark::Latin1)
        });
    let use_bytes = use_bytes || marked || (!ascii && !utf8 && native != NativeEncoding::Utf8);
    let encoding = if use_bytes {
        SubstitutionEncoding::Bytes
    } else if !utf8 {
        SubstitutionEncoding::Native
    } else if fixed || perl {
        SubstitutionEncoding::Utf8
    } else {
        SubstitutionEncoding::Wide
    };
    encoding.validate(
        heap,
        interner,
        pattern_id,
        SubstitutionInput::Pattern,
        caller_env,
    )?;
    encoding.validate(
        heap,
        interner,
        replacement_id,
        SubstitutionInput::Replacement,
        caller_env,
    )?;
    let (originals, _ids) = subject_snapshot(heap, operands[2])?;
    let output_ids =
        heap.reserve_workspace(originals.len().saturating_mul(STRING_ELEMENT_BYTES))?;
    let byte_replacement = ByteReplacement {
        id: replacement_id,
        mark: if marked {
            EncMark::Bytes
        } else {
            EncMark::Unknown
        },
    };
    let (pattern_raw, _pattern_raw_charge) = position_text(heap, interner, pattern_id, use_bytes)?;
    let (replacement, _replacement_charge) =
        position_text(heap, interner, replacement_id, use_bytes)?;
    if !fixed {
        regex_workspace_guard(&pattern_raw)?;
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
        let pattern_bytes = interner.string_bytes(pattern_id);
        if fixed || (!ignore_case && bytes_regex_is_literal(pattern_bytes)) {
            let _literal_charge;
            let escaped;
            let regex_text = if fixed {
                _literal_charge = heap.reserve_workspace(pattern_bytes.len().saturating_mul(2))?;
                escaped = escape_literal_bytes_regex(pattern_bytes);
                &escaped
            } else {
                &pattern_raw
            };
            let re = compile_perl(heap, regex_text, ignore_case, true)?;
            let mode = if fixed {
                BytesReplacementMode::Fixed
            } else {
                BytesReplacementMode::Tre
            };
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                byte_replacement,
                &originals,
                op,
                mode,
            )?;
            drop(output_ids);
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        // Anchored/repeated EREs such as summary.data.frame's `^ +` are
        // not literals, yet GNU still scans them byte-wise under useBytes.
        // The tagged-NFA POSIX engine covers that lattice directly in the
        // byte-mapped coordinate system, including case variants.
        if !fixed {
            validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
            if r_core::regex::SessionPattern::supports_captures(heap, &pattern_raw)? {
                let out = posix_bytes_substitute(
                    heap,
                    interner,
                    &pattern_raw,
                    ignore_case,
                    byte_replacement,
                    &originals,
                    op,
                )?;
                drop(output_ids);
                let value = heap.alloc(RObject::String(out));
                copy_shallow_attributes(heap, operands[2], value);
                return Ok(value);
            }
        }
    }
    if perl && !fixed {
        if use_bytes {
            let re = compile_perl_with_report(
                heap,
                interner,
                &pattern_raw,
                ignore_case,
                true,
                caller_env,
            )?;
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                byte_replacement,
                &originals,
                op,
                BytesReplacementMode::Perl,
            )?;
            drop(output_ids);
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        let re =
            compile_perl_with_report(heap, interner, &pattern_raw, ignore_case, ascii, caller_env)?;
        let mut out = Vec::with_capacity(originals.len());
        for (element, original) in originals.iter().enumerate() {
            encoding.validate(
                heap,
                interner,
                *original,
                SubstitutionInput::Subject(element),
                caller_env,
            )?;
            let (text, _text_charge) = position_text(heap, interner, *original, false)?;
            if text == "\0NA" {
                out.push(*original);
                continue;
            }
            let mut result = ReplacementOutput::default();
            let mut copied = 0;
            let mut cursor = 0;
            let mut last_end = None;
            let mut missing = false;
            while cursor <= text.len() {
                heap.check_numerical_limits()?;
                let Some(caps) =
                    re.reported(text.as_str(), cursor, element, heap, interner, caller_env)?
                else {
                    break;
                };
                let m = caps
                    .get(0)
                    .ok_or(EvalError::TypeError("invalid match offsets"))?;
                if Some(m.end()) != last_end {
                    if replacement == "\0NA" {
                        missing = true;
                        break;
                    }
                    result.append(heap, &text.as_bytes()[copied..m.start()])?;
                    result.expand(heap, &replacement, &caps)?;
                    copied = m.end();
                    last_end = Some(m.end());
                    if op == SUB_FN {
                        break;
                    }
                }
                if m.start() != m.end() {
                    cursor = m.end()
                } else if m.end() < text.len() {
                    cursor = text.ceil_char_boundary(m.end() + 1)
                } else {
                    break;
                }
            }
            result.append(heap, &text.as_bytes()[copied..])?;
            out.push(if missing {
                interner.intern_string("\0NA")
            } else if last_end.is_none() {
                *original
            } else {
                result.store(heap, interner, EncMark::Utf8)?
            });
        }
        drop(output_ids);
        let value = heap.alloc(RObject::String(out));
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    if !fixed {
        validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
    }
    // Wide TRE and UTF-8 fixed replacements produce UTF-8 bytes. The
    // interner clears the mark for ASCII. Unchanged subjects keep their ID.
    let output_mark = match encoding {
        SubstitutionEncoding::Wide | SubstitutionEncoding::Utf8 => EncMark::Utf8,
        SubstitutionEncoding::Native => EncMark::Unknown,
        SubstitutionEncoding::Bytes => byte_replacement.mark,
    };
    let replacement_is_na = replacement == "\0NA";
    // Keep the full subject for every search. Starting a new regular
    // expression on each suffix would make ^ match after the first hit.
    // POSIX alternatives compete for the longest match at the first
    // matching position. Keep the tagged engine's capture boundaries for
    // replacement references, including when the prefix is multibyte.
    // The fallback engine uses Unicode decimal digits and whitespace.
    // TRE's class escapes follow GNU's locale-specific wctype tables.
    let class_escape = pattern_raw.as_bytes().windows(2).any(|pair| {
        matches!(
            pair,
            [
                b'\\',
                b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'<' | b'>' | b'b' | b'B'
            ]
        )
    });
    let tagged = !fixed
        && (pattern_raw.contains('|') || pattern_raw.contains("[:") || class_escape || ignore_case)
        && r_core::regex::SessionPattern::supports_captures(heap, &pattern_raw)?;
    let ascii_fold = ignore_case && use_bytes;
    let fancy = if fixed || tagged {
        None
    } else {
        let _pattern_fold;
        let folded;
        let _translation = admission::scan(heap, &pattern_raw)?;
        let source = translate_posix_classes(if ascii_fold {
            _pattern_fold = heap.reserve_workspace(pattern_raw.len())?;
            folded = pattern_raw.to_ascii_lowercase();
            &folded
        } else {
            &pattern_raw
        });
        Delegate::build(heap, &source, ignore_case && !use_bytes, false)?.ok()
    };
    let fallback = (!fixed && fancy.is_none())
        .then(|| {
            if tagged {
                r_core::regex::SessionPattern::captures_with_case(heap, &pattern_raw, ignore_case)
            } else {
                r_core::regex::SessionPattern::search_with_case(heap, &pattern_raw, ignore_case)
            }
        })
        .transpose()?;
    let mut out = Vec::with_capacity(originals.len());
    for (element, original) in originals.into_iter().enumerate() {
        encoding.validate(
            heap,
            interner,
            original,
            SubstitutionInput::Subject(element),
            caller_env,
        )?;
        let (text, _text_charge) = position_text(heap, interner, original, use_bytes)?;
        if text == "\0NA" {
            out.push(original);
            continue;
        }
        let folded;
        let _folded;
        let hay = if ascii_fold {
            _folded = heap.reserve_workspace(text.len())?;
            folded = text.to_ascii_lowercase();
            folded.as_str()
        } else {
            text.as_str()
        };
        let mapped = if fallback.is_some() {
            let (chars, chars_charge) = wide_chars(heap, &text)?;
            let (mut offsets, offset_charge) = workspace_vec(heap, chars.len().saturating_add(1))?;
            offsets.extend(text.char_indices().map(|(i, _)| i));
            offsets.push(text.len());
            Some((chars, offsets, chars_charge, offset_charge))
        } else {
            None
        };
        let mut result = ReplacementOutput::default();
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
            } else if let (Some(re), Some((chars, offsets, _, _))) = (&fallback, &mapped) {
                let from = offsets.partition_point(|&x| x < cursor);
                let (start, end) = if tagged {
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
            result.append(heap, &text.as_bytes()[cursor..start])?;
            // GNU suppresses a second replacement for an empty match
            // immediately after a nonempty match, but still advances.
            if last_end != Some(end) {
                last_end = Some(end);
                if replacement_is_na {
                    break;
                }
                if fixed {
                    result.append(heap, replacement.as_bytes())?;
                } else {
                    expand_tre_replacement_bytes(
                        heap,
                        replacement.as_bytes(),
                        text.as_bytes(),
                        &captures,
                        &mut result,
                    )?;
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
                result.append(heap, &text.as_bytes()[cursor..next])?;
                cursor = next;
            }
        }
        out.push(if last_end.is_none() {
            original
        } else if replacement_is_na {
            interner.intern_string("\0NA")
        } else {
            result.append(heap, &text.as_bytes()[cursor..])?;
            result.store(heap, interner, output_mark)?
        });
    }
    drop(output_ids);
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
        heap.check_allocation(texts.len(), STRING_ELEMENT_BYTES)?;
        let mut missing = agrep_buffer(heap, texts.len())?;
        missing.resize(texts.len(), pattern_id);
        let out = roots.protect(heap.alloc(RObject::String(missing)));
        return if let Some(names) = get_attrib(heap, interner, operands[1], "names") {
            heap.check_allocation(vector_length(heap, out).unwrap_or(0), STRING_ELEMENT_BYTES)?;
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
    let decode = |heap: &mut Heap, id| {
        use std::borrow::Cow;
        let bytes = interner.string_bytes(id);
        if use_bytes || interner.enc_mark(id) == EncMark::Latin1 {
            let (text, charge) = position_text(heap, interner, id, use_bytes)?;
            return Ok::<_, EvalError>((Cow::Owned(text), Some(charge)));
        }
        if let Some(substitute) = tre_wide_substitution(interner, id, heap.io.native_encoding) {
            // At most four bytes per input byte, with both old and new
            // buffers live during geometric String growth.
            let charge = heap.reserve_workspace(bytes.len().saturating_mul(12).max(8))?;
            return Ok((Cow::Owned(substitute.render(bytes)), Some(charge)));
        }
        Ok((interner.utf8_text(id), None))
    };
    let (pattern, _pattern_charge) = decode(heap, pattern_id)?;
    let (mut matcher, _graph) =
        ApproxPattern::new_in_session(heap, &pattern, fixed, ignore_case, costs, bounds)
            .map_err(EvalError::Condition)?;
    let exact = if matcher.needs_exact_captures() {
        Some(compile_perl(heap, &pattern, ignore_case, use_bytes)?)
    } else {
        None
    };
    let count = regex_subject_ids(heap, operands[1]).len();
    let names = if id != AGREPL && value_form {
        get_attrib(heap, interner, operands[1], "names")
    } else {
        None
    };
    // Return indices directly, or retain the selected string IDs alongside
    // their optional names. No intermediate Vec<usize> or second scan.
    let values = value_form && id != AGREPL;
    let (mut integers, initial) = workspace_vec(heap, if id == AGREPL { count } else { 0 })?;
    let mut integer_charge = Some(initial);
    let mut string_charge = None;
    let mut name_charge = None;
    let mut strings = Vec::new();
    let mut kept_names = Vec::new();
    for i in 0..count {
        let text = regex_subject_ids(heap, operands[1])[i];
        heap.check_numerical_limits()?;
        let bytes = interner.string_bytes(text);
        let matched = if bytes == b"\0NA" {
            false
        } else if let Some(regex) = &exact {
            let (subject, _subject_charge) = decode(heap, text)?;
            regex.is_match(heap, &subject)?
        } else if use_bytes {
            matcher
                .is_match_bytes(bytes)
                .map_err(EvalError::TypeError)?
        } else {
            let (subject, _subject_charge) = decode(heap, text)?;
            matcher.is_match(&subject).map_err(EvalError::TypeError)?
        };
        if id == AGREPL {
            integers.push(i32::from(matched));
        } else if matched && values {
            let needed = strings.len() + 1;
            MatchRows::grow(heap, &mut strings, &mut string_charge, needed)?;
            strings.push(text);
            if let Some(&name) = names.and_then(|n| regex_subject_ids(heap, n).get(i)) {
                let needed = kept_names.len() + 1;
                MatchRows::grow(heap, &mut kept_names, &mut name_charge, needed)?;
                kept_names.push(name);
            }
        } else if matched {
            let needed = integers.len() + 1;
            MatchRows::grow(heap, &mut integers, &mut integer_charge, needed)?;
            integers.push(
                i32::try_from(i + 1)
                    .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?,
            );
        }
    }
    let has_names = names.is_some();
    drop(integer_charge);
    if id == AGREPL {
        return Ok(heap.alloc(RObject::Logical(integers)));
    }
    if !values {
        return Ok(heap.alloc(RObject::Integer(integers)));
    }
    drop(string_charge);
    heap.check_allocation(strings.len(), STRING_ELEMENT_BYTES)?;
    let out = roots.protect(heap.alloc(RObject::String(strings)));
    if has_names {
        drop(name_charge);
        heap.check_allocation(kept_names.len(), STRING_ELEMENT_BYTES)?;
        let kept = roots.protect(heap.alloc(RObject::String(kept_names)));
        heap.check_allocation(vector_length(heap, out).unwrap_or(0), STRING_ELEMENT_BYTES)?;
        return copy_with_attrib(heap, interner, out, "names", kept).map_err(RSignal::from);
    }
    Ok(out)
}
