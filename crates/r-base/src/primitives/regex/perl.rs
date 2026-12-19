use super::common::STRING_ELEMENT_BYTES;
use super::positions::MatchRows;
use super::*;

/// Compiled Perl matcher plus the startup-verb match-time arrangement that
/// fancy-regex cannot encode in the pattern itself.
type GroupMap = std::rc::Rc<perl_dialect::layout::Groups>;

pub(super) struct Backend {
    pub(super) groups: Option<GroupMap>,
    pub(super) regex: Delegate,
    pub(super) control: Option<CompiledControl>,
    not_empty_atstart: bool,
}

pub(super) struct CompiledControl {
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
    pub(super) fn at_continuation<'t>(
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

pub(in crate::primitives) struct PerlRegex(pub(super) Engine);

pub(super) enum Engine {
    Backend(Box<Backend>),
    Control(Box<perl_dialect::control::Program>),
}

pub(in crate::primitives) struct PerlMatch<'t> {
    pub(super) text: &'t [u8],
    start: usize,
    end: usize,
}

impl PerlMatch<'_> {
    pub(in crate::primitives) fn start(&self) -> usize {
        self.start
    }
    pub(in crate::primitives) fn end(&self) -> usize {
        self.end
    }
}

pub(super) enum PerlCaptures<'t> {
    Backend(fancy_regex::Captures<'t, str>, Option<GroupMap>),
    Control(&'t str, perl_dialect::control::Captures),
}

impl<'t> PerlCaptures<'t> {
    pub(super) fn get(&self, group: usize) -> Option<PerlMatch<'t>> {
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
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Backend(caps, groups) => groups
                .as_ref()
                .map_or_else(|| caps.len(), |map| map.slots.len()),
            Self::Control(_, spans) => spans.len(),
        }
    }
}

impl PerlRegex {
    pub(super) fn captures_from_pos<'t>(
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

    pub(super) fn reported<'t>(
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
    pub(in crate::primitives) fn split_code_units(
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

    pub(in crate::primitives) fn find_delimiter<'t>(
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
    pub(super) fn is_match(&self, heap: &mut Heap, text: &str) -> Result<bool, EvalError> {
        self.captures_from_pos(heap, text, 0)
            .map(|m| m.is_some())
            .map_err(|err| match err {
                RunError::Session(error) => error,
                RunError::Limit(reason) => EvalError::Condition(reason.into()),
            })
    }
    pub(super) fn capture_names(&self) -> Box<dyn Iterator<Item = Option<&str>> + '_> {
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
pub(in crate::primitives) fn compile_perl_with_report(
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

pub(in crate::primitives) fn compile_perl(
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
