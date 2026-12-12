//! Approximate POSIX substring matching. Capture tags are unnecessary for
//! agrep, which asks only whether some path fits the edit bounds. Compile
//! the existing expression tree into a Thompson graph and advance two
//! frontiers, charging edits only on character transitions.

use super::{Anchor, Node, parse_pattern, validate_bounded};
use std::collections::VecDeque;

// Keep the parser stack shallow on Wasm, and charge every expanded node,
// including empty groups and repeated class payloads, before copying it.
const MAX_DEPTH: usize = 32;
const MAX_PROGRAM: usize = 32_768;
const MAX_WORK: usize = 32 * 1024 * 1024;
const TOO_LARGE: &str = "approximate regular expression is too complex";

enum State {
    Accept,
    Assert(Anchor, usize),
    Split(usize, usize),
    Consume(Node, usize),
}

#[derive(Default)]
struct Program {
    states: Vec<State>,
    size: usize,
}

impl Program {
    fn charge(&mut self, amount: usize) -> Result<(), &'static str> {
        self.size = self.size.saturating_add(amount);
        if self.size > MAX_PROGRAM {
            return Err(TOO_LARGE);
        }
        Ok(())
    }

    fn push(&mut self, state: State) -> Result<usize, &'static str> {
        // Synthetic splits for alternatives and optional repetitions occupy
        // storage even though they are not separate nodes in the syntax tree.
        if self.states.len() > MAX_PROGRAM {
            return Err(TOO_LARGE);
        }
        self.states.try_reserve(1).map_err(|_| TOO_LARGE)?;
        let index = self.states.len();
        self.states.push(state);
        Ok(index)
    }

    fn compile(&mut self, node: &Node, exit: usize) -> Result<usize, &'static str> {
        self.charge(1)?;
        match node {
            Node::Char(_) | Node::Any | Node::Class { .. } => {
                self.charge(class_size(node))?;
                self.push(State::Consume(node.clone(), exit))
            }
            Node::Anchor(anchor) => self.push(State::Assert(*anchor, exit)),
            Node::Group(inner, _) => self.compile(inner, exit),
            Node::Concat(parts) => parts
                .iter()
                .rev()
                .try_fold(exit, |next, part| self.compile(part, next)),
            Node::Alt(branches) => {
                let mut branches = branches.iter();
                let mut entry = self.compile(branches.next().ok_or(TOO_LARGE)?, exit)?;
                for branch in branches {
                    let alternative = self.compile(branch, exit)?;
                    entry = self.push(State::Split(entry, alternative))?;
                }
                Ok(entry)
            }
            Node::Opt(inner) => self.repeat(inner, 0, 1, exit),
            Node::Star(inner, _) => self.repeat(inner, 0, usize::MAX, exit),
            Node::Plus(inner, _) => self.repeat(inner, 1, usize::MAX, exit),
            Node::Repeat(inner, min, max) => self.repeat(inner, *min, *max, exit),
        }
    }

    fn repeat(
        &mut self,
        inner: &Node,
        min: usize,
        max: usize,
        exit: usize,
    ) -> Result<usize, &'static str> {
        let mut next = exit;
        if max == usize::MAX {
            let loop_head = self.push(State::Accept)?;
            let body = self.compile(inner, loop_head)?;
            self.states[loop_head] = State::Split(body, exit);
            next = loop_head;
        } else {
            for _ in min..max {
                let body = self.compile(inner, next)?;
                next = self.push(State::Split(body, exit))?;
            }
        }
        for _ in 0..min {
            next = self.compile(inner, next)?;
        }
        Ok(next)
    }
}

fn class_size(atom: &Node) -> usize {
    match atom {
        Node::Class { chars, ranges, .. } => chars.len() + ranges.len(),
        _ => 0,
    }
}

fn accepts(atom: &Node, ch: char, ignore_case: bool) -> bool {
    match atom {
        Node::Any => true,
        Node::Char(expected) => {
            *expected == ch
                || (ignore_case
                    && crate::support::wctype::is_cased(*expected)
                    && (crate::unicode_case::simple_lowercase(*expected) == ch
                        || crate::unicode_case::simple_uppercase(*expected) == ch))
        }
        Node::Class {
            negate,
            ranges,
            chars,
            classes,
        } => {
            let mut tests = *classes;
            tests.ignore_case = ignore_case;
            tests.matches(ch, ranges, chars) != *negate
        }
        _ => unreachable!("only character nodes consume input"),
    }
}

#[derive(Clone, Copy, Default)]
struct Score {
    cost: u32,
    edits: [u32; 3],
}

#[derive(Clone, Copy)]
enum Edit {
    Insert,
    Delete,
    Substitute,
}

struct Limits {
    costs: [u32; 3],
    max_cost: u32,
    counts: [u32; 3],
    total: u32,
}

impl Limits {
    fn edit(&self, mut score: Score, edit: Edit) -> Option<Score> {
        // With a zero total cost bound TRE selects its exact matcher,
        // even if one of the individual edits would itself be free.
        if self.max_cost == 0 {
            return None;
        }
        let i = edit as usize;
        score.cost = score.cost.checked_add(self.costs[i])?;
        score.edits[i] += 1;
        (score.cost <= self.max_cost
            && score.edits[i] <= self.counts[i]
            && score.edits.iter().sum::<u32>() <= self.total)
            .then_some(score)
    }
}

struct Frontier {
    best: Vec<Option<Score>>,
    pending: VecDeque<usize>,
    queued: Vec<bool>,
    visited: Vec<usize>,
}

impl Frontier {
    fn new(size: usize) -> Result<Self, &'static str> {
        // At most one pending entry per state and one visit per offset.
        // Reserve once before matching so offers never allocate in the loop.
        let mut best = Vec::new();
        let mut queued = Vec::new();
        let mut pending = VecDeque::new();
        let mut visited = Vec::new();
        best.try_reserve_exact(size).map_err(|_| TOO_LARGE)?;
        queued.try_reserve_exact(size).map_err(|_| TOO_LARGE)?;
        pending.try_reserve_exact(size).map_err(|_| TOO_LARGE)?;
        visited.try_reserve_exact(size).map_err(|_| TOO_LARGE)?;
        best.resize(size, None);
        queued.resize(size, false);
        Ok(Self {
            best,
            pending,
            queued,
            visited,
        })
    }

    fn offer(&mut self, state: usize, score: Score) {
        let slot = &mut self.best[state];
        if let Some(old) = slot {
            // Like TRE, keep the cheapest path to each state at this offset.
            // Strict improvement also terminates nullable and zero-cost loops.
            if score.cost >= old.cost {
                return;
            }
        } else {
            self.visited.push(state);
        }
        *slot = Some(score);
        if !self.queued[state] {
            self.pending.push_back(state);
            self.queued[state] = true;
        }
    }

    fn clear(&mut self) {
        for id in self.visited.drain(..) {
            self.best[id] = None;
            self.queued[id] = false;
        }
        self.pending.clear();
    }
}

pub struct ApproxPattern {
    program: Program,
    start: usize,
    backrefs: bool,
    ignore_case: bool,
    limits: Limits,
    current: Frontier,
    next: Frontier,
}

impl ApproxPattern {
    /// Reject oversized raw input before decoding a bytes or latin1 pattern.
    /// A single Unicode scalar can occupy up to four UTF-8 bytes.
    pub fn check_encoded_size(bytes: usize, single_byte: bool) -> Result<(), &'static str> {
        let width = if single_byte { 1 } else { 4 };
        if bytes > MAX_PROGRAM * width {
            return Err(TOO_LARGE);
        }
        Ok(())
    }

    /// Bounds are in base:::.amatch_bounds order. Missing components have
    /// no limit; fractional costs scale with the largest operation cost.
    pub fn new(
        pattern: &str,
        fixed: bool,
        ignore_case: bool,
        costs: [u32; 3],
        bounds: [f64; 5],
    ) -> Result<Self, String> {
        Self::new_in_locale(
            pattern,
            fixed,
            ignore_case,
            costs,
            bounds,
            crate::locale::NativeEncoding::Utf8,
        )
    }

    pub fn new_in_locale(
        pattern: &str,
        fixed: bool,
        ignore_case: bool,
        costs: [u32; 3],
        bounds: [f64; 5],
        native: crate::locale::NativeEncoding,
    ) -> Result<Self, String> {
        let len = pattern.chars().take(MAX_PROGRAM + 1).count();
        if len == 0 {
            return Err("'pattern' must be a non-empty character string".into());
        }
        if len > MAX_PROGRAM {
            return Err(TOO_LARGE.into());
        }
        let mut program = Program::default();
        let accept = program.push(State::Accept)?;
        let mut backrefs = false;
        let start = if fixed {
            pattern.chars().rev().try_fold(accept, |next, ch| {
                program.push(State::Consume(Node::Char(ch), next))
            })?
        } else {
            // Run this guard before either recursive parser. It counts an
            // opening group even inside unsupported extension syntax.
            check_depth(pattern)?;
            backrefs = validate_bounded(pattern, MAX_DEPTH as i32)
                .map_err(|error| format!("regcomp error:  '{}'", error.reason()))?;
            let (mut tree, _) = parse_pattern(pattern);
            if native != crate::locale::NativeEncoding::Utf8 {
                tree.configure_classes(false, true);
            }
            program.compile(&tree, accept)?
        };
        let limit = |value: f64, scale: f64| {
            if value.is_nan() {
                i32::MAX as u32
            } else {
                let absolute = if value < 1.0 {
                    value * len as f64 * scale
                } else {
                    value
                };
                absolute.ceil() as u32
            }
        };
        let limits = Limits {
            costs,
            max_cost: limit(bounds[0], f64::from(*costs.iter().max().unwrap())),
            // amatch_regaparams assigns the first component after cost to
            // TRE's max_del, and the second to max_ins.
            counts: [
                limit(bounds[2], 1.0),
                limit(bounds[1], 1.0),
                limit(bounds[3], 1.0),
            ],
            total: limit(bounds[4], 1.0),
        };
        let size = program.states.len();
        Ok(Self {
            program,
            start,
            backrefs,
            ignore_case,
            limits,
            current: Frontier::new(size)?,
            next: Frontier::new(size)?,
        })
    }

    /// Backreferences need a capture-aware engine only in exact mode.
    pub fn needs_exact_captures(&self) -> bool {
        self.backrefs && self.limits.max_cost == 0
    }

    pub fn is_match(&mut self, subject: &str) -> Result<bool, &'static str> {
        self.match_chars(subject.chars())
    }

    pub fn is_match_bytes(&mut self, subject: &[u8]) -> Result<bool, &'static str> {
        self.match_chars(subject.iter().copied().map(char::from))
    }

    fn match_chars(&mut self, subject: impl Iterator<Item = char>) -> Result<bool, &'static str> {
        // tre_regaexec rejects backreferences when edits are enabled.
        // agrep treats that per-subject status as a non-match.
        if self.backrefs {
            return Ok(false);
        }
        let mut budget = MAX_WORK;
        self.current.clear();
        self.next.clear();
        // Restart at each offset for unanchored substring searches. The
        // last offset still needs the deletion and end-assertion closure.
        let mut previous = None;
        for input in subject.map(Some).chain([None]) {
            self.current.offer(self.start, Score::default());
            while let Some(id) = self.current.pending.pop_front() {
                self.current.queued[id] = false;
                budget = budget.checked_sub(1).ok_or(TOO_LARGE)?;
                let score = self.current.best[id].expect("a queued state has a score");
                match &self.program.states[id] {
                    State::Accept => return Ok(true),
                    State::Assert(anchor, to) => {
                        if Anchor::accepts(*anchor as u8, previous, input) {
                            self.current.offer(*to, score);
                        }
                    }
                    State::Split(left, right) => {
                        self.current.offer(*left, score);
                        self.current.offer(*right, score);
                    }
                    State::Consume(atom, to) => {
                        if let Some(deleted) = self.limits.edit(score, Edit::Delete) {
                            self.current.offer(*to, deleted);
                        }
                        if let Some(ch) = input {
                            budget = budget.checked_sub(class_size(atom)).ok_or(TOO_LARGE)?;
                            if accepts(atom, ch, self.ignore_case) {
                                self.next.offer(*to, score);
                            } else if let Some(substituted) =
                                self.limits.edit(score, Edit::Substitute)
                            {
                                self.next.offer(*to, substituted);
                            }
                            if let Some(inserted) = self.limits.edit(score, Edit::Insert) {
                                self.next.offer(id, inserted);
                            }
                        }
                    }
                }
            }
            previous = input;
            self.current.clear();
            std::mem::swap(&mut self.current, &mut self.next);
        }
        Ok(false)
    }
}

fn check_depth(pattern: &str) -> Result<(), &'static str> {
    let mut depth = 0usize;
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '[' => {
                chars.next_if_eq(&'^');
                chars.next_if_eq(&']');
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            '(' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(TOO_LARGE);
                }
            }
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontier_improvements_do_not_duplicate_pending_or_visited_entries() {
        let mut frontier = Frontier::new(1).unwrap();
        for cost in (0..1000).rev() {
            frontier.offer(
                0,
                Score {
                    cost,
                    ..Score::default()
                },
            );
        }
        assert_eq!(frontier.pending.len(), 1);
        assert_eq!(frontier.visited, [0]);
        assert_eq!(frontier.best[0].unwrap().cost, 0);
        frontier.clear();
        frontier.offer(0, Score::default());
        assert_eq!(frontier.pending.len(), 1);
        assert_eq!(frontier.visited, [0]);
    }

    #[test]
    fn approximate_compiler_bounds_postfix_chains_and_synthetic_splits() {
        let compile = |pat: &str| ApproxPattern::new(pat, false, false, [1; 3], [0.0; 5]);
        let repeated = "{1}".repeat(4000);
        assert!(compile(&format!("(a){repeated}\\1")).is_err());
        assert!(compile(&"(a|b|c|d){255}".repeat(20)).is_err());
        let mut regex = compile(r"^(a?|b)*$").unwrap();
        assert!(regex.is_match_bytes(b"aba").unwrap());
        assert!(!regex.is_match_bytes(b"abc").unwrap());
        assert!(regex.is_match("").unwrap());
        assert!(ApproxPattern::check_encoded_size(MAX_PROGRAM + 1, true).is_err());
        assert!(ApproxPattern::check_encoded_size(MAX_PROGRAM * 4, false).is_ok());
    }
}
