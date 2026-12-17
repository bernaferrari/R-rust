//! Session reservations for the regex compiler and delegated engines.
//! fancy-regex exposes per-delegate size limits, not an allocator hook.
//! Charge a source-based estimate for parser, VM and captures in addition
//! to those explicit limits. It is not a measurement of backend RSS.
use super::{EvalError, Heap, WorkspaceCharge};

#[derive(Debug)]
pub(super) enum BuildError {
    Syntax,
    Session(EvalError),
}

impl From<EvalError> for BuildError {
    fn from(error: EvalError) -> Self {
        Self::Session(error)
    }
}

impl BuildError {
    pub(super) fn diagnostic(self, invalid: impl FnOnce() -> EvalError) -> EvalError {
        match self {
            Self::Syntax => invalid(),
            Self::Session(error) => error,
        }
    }
}

// The token scanner can store one control per escape or group. Flat
// rewrites additionally build at most eight prefix probes, with both
// the old and new allocations live as each String grows.
pub(super) fn scan(heap: &mut Heap, source: &str) -> Result<WorkspaceCharge, EvalError> {
    let operators = source.matches(['(', '\\']).count();
    heap.reserve_workspace(
        source
            .len()
            .saturating_mul(32)
            .saturating_add(operators.saturating_mul(256))
            .saturating_add(1024),
    )
}

pub(super) fn tree(heap: &mut Heap, source: &str) -> Result<WorkspaceCharge, EvalError> {
    heap.reserve_workspace(
        source
            .chars()
            .count()
            .saturating_mul(4 * size_of::<fancy_regex::Expr>())
            .saturating_add(source.len().saturating_mul(4))
            .saturating_add(1024),
    )
}

pub(super) struct Delegate {
    regex: fancy_regex::Regex,
    _program: WorkspaceCharge,
    _limits: WorkspaceCharge,
    _captures: WorkspaceCharge,
}

impl std::ops::Deref for Delegate {
    type Target = fancy_regex::Regex;
    fn deref(&self) -> &Self::Target {
        &self.regex
    }
}

impl Delegate {
    pub(super) fn build(
        heap: &mut Heap,
        source: &str,
        ignore_case: bool,
        not_empty: bool,
    ) -> Result<fancy_regex::Result<Self>, EvalError> {
        Self::bounded(heap, source, ignore_case, not_empty, 10 * 1024 * 1024)
    }
    pub(super) fn atom(
        heap: &mut Heap,
        source: &str,
    ) -> Result<fancy_regex::Result<Self>, EvalError> {
        Self::bounded(heap, source, false, false, 64 * 1024)
    }
    fn bounded(
        heap: &mut Heap,
        source: &str,
        ignore_case: bool,
        not_empty: bool,
        max_nfa: usize,
    ) -> Result<fancy_regex::Result<Self>, EvalError> {
        let program = tree(heap, source)?;
        // Start small to keep ordinary matches viable under a low cap.
        // Retry size failures only, admitting a larger budget before
        // each build. Keep the backend's ordinary NFA ceiling.

        const DFA: usize = 64 * 1024;
        let mut nfa = 64 * 1024;
        loop {
            heap.check_numerical_limits()?;
            let limits = heap.reserve_workspace(nfa + DFA)?;
            let mut builder = fancy_regex::RegexBuilder::new(source);
            builder
                .case_insensitive(ignore_case)
                .delegate_size_limit(nfa)
                .delegate_dfa_size_limit(DFA);
            if not_empty {
                builder.find_not_empty(true);
            }
            match builder.build() {
                Err(fancy_regex::Error::CompileError(ref e))
                    if nfa < max_nfa
                        && matches!(e.as_ref(),
                            fancy_regex::CompileError::InnerError(inner) if inner.size_limit().is_some()
                        ) =>
                {
                    nfa = (nfa * 2).min(max_nfa)
                }
                Err(error) => return Ok(Err(error)),
                Ok(regex) => {
                    // An empty-match retry may keep the first capture set
                    // alive while searching for its nonempty successor.
                    let slots = regex.captures_len().saturating_mul(2);
                    let captures = heap.reserve_workspace(
                        slots.saturating_mul(size_of::<Option<(usize, usize)>>()),
                    )?;
                    return Ok(Ok(Self {
                        regex,
                        _program: program,
                        _limits: limits,
                        _captures: captures,
                    }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_delegates_share_the_original_owner_and_release_on_failure() {
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        let cap = baseline + 200 * 1024;
        heap.limits.memory_cap_bytes = Some(cap);
        let re = Delegate::build(&mut heap, "(a)", false, false)
            .unwrap()
            .unwrap();
        let retained = heap.payload_bytes();
        assert!(retained > baseline);
        assert!(matches!(
            Delegate::build(&mut heap, "(b)", false, false),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), retained);
        let original = std::mem::take(&mut heap);
        let other = heap.payload_bytes();
        drop(re);
        assert_eq!(heap.payload_bytes(), other);
        assert_eq!(original.payload_bytes(), baseline);
        let mut heap = original;
        assert!(
            Delegate::build(&mut heap, "(", false, false)
                .unwrap()
                .is_err()
        );
        assert_eq!(heap.payload_bytes(), baseline);
        assert!(
            Delegate::build(&mut heap, "(a)", false, false)
                .unwrap()
                .is_ok()
        );
        assert_eq!(heap.limits.memory_cap_bytes, Some(cap));
        assert_eq!(heap.payload_bytes(), baseline);
    }
}
