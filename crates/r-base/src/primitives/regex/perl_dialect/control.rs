//! Bounded backtracking for PCRE controls that cannot be expressed as a
//! source rewrite. Only the compiler walks the AST recursively. At run time
//! choices, assertions, cuts and marks share a single explicit stack. Thus a
//! mark disappears precisely when backtracking or an atomic exit crosses it.
use super::super::admission::{self, BuildError, Delegate};
use super::{ControlVerb as Verb, parse_limit, scan_controls, startup_settings};
use fancy_regex::{Assertion, Expr, LookAround, RegexInput};
use r_core::{
    eval::EvalError,
    heap::{Heap, WorkspaceCharge},
};

const WORKSPACE: usize = 4 * 1024 * 1024;
const MAX_STEPS: usize = 1_000_000;
const MATCH: &str = "match limit exceeded";
const DEPTH: &str = "matching depth limit exceeded";
const HEAP: &str = "heap limit exceeded";
type Span = (usize, usize);
type Result<T> = std::result::Result<T, &'static str>;
// PCRE match limits are warnings. A host memory or cancellation failure
// must instead stop the operation, even under suppressWarnings().
pub(in super::super) enum RunError {
    Limit(&'static str),
    Session(EvalError),
}

impl From<&'static str> for RunError {
    fn from(limit: &'static str) -> Self {
        Self::Limit(limit)
    }
}

impl From<EvalError> for RunError {
    fn from(error: EvalError) -> Self {
        Self::Session(error)
    }
}

pub(in super::super) struct Captures {
    spans: Vec<Span>,
    _state: WorkspaceCharge,
}

impl std::ops::Deref for Captures {
    type Target = [Span];
    fn deref(&self) -> &[Span] {
        &self.spans
    }
}

const UNSET: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq)]
enum Region {
    Atomic,
    Positive,
    Negative,
}

/// On a continuation byte, an any-character opcode advances to the next
/// UTF-8 boundary, while class and property opcodes consume a single byte.
/// PCRE compiles a singleton positive class into a literal byte sequence.
#[derive(Clone, Copy)]
enum Interior {
    Scalar,
    Byte,
    Literal,
}
impl Interior {
    fn for_atom(expr: &Expr) -> Self {
        match expr {
            Expr::Any { .. } => Self::Scalar,
            Expr::Delegate { inner, .. } if inner.eq_ignore_ascii_case(r"\p{Any}") => Self::Scalar,
            Expr::Delegate { inner, .. } => {
                if let Some(class) = inner.strip_prefix('[').and_then(|c| c.strip_suffix(']'))
                    && let Some((super::Endpoint::Literal(_), end)) =
                        super::endpoint(class.as_bytes(), 0)
                    && end == class.len()
                {
                    return Self::Literal;
                }
                Self::Byte
            }
            _ => Self::Byte,
        }
    }
}
enum Op {
    Literal(String),
    Atom(Box<Delegate>, Interior),
    Open(usize),
    Close(usize),
    Jump(usize),
    Split(usize, usize),
    IfMissing(usize, usize),
    Seal,
    Backref(usize),
    Reset(usize),
    Loop {
        slot: usize,
        lo: usize,
        hi: usize,
        greedy: bool,
        exit: usize,
        group: bool,
        retry: bool,
    },
    Enter(Region, usize, usize),
    Leave,
    Verb(Verb, Option<String>, usize),
    Keep,
    Anchor,
    FinalEnd,
}

#[derive(Default)]
pub(crate) struct Program {
    pub(in super::super) code_units: bool,
    code: Vec<Op>,
    _code_charge: Option<WorkspaceCharge>,
    pub(crate) names: Vec<Option<String>>,
    repeats: usize,
    repeat_depth: usize,
    limits: [Option<u32>; 3],
    first: Option<usize>,
    last: Option<char>,
    minimum: usize,
    atoms: usize,
    not_empty: bool,
    not_empty_atstart: bool,
}

#[derive(Clone)]
struct State {
    pc: usize,
    pos: usize,
    captures: Vec<Span>,
    counters: Vec<Span>,
    depth: usize,
    region: Option<usize>,
}

enum Frame {
    Resume(State, usize),
    Region(State, Region),
    Mark(usize, usize),
    Cut(Verb, usize),
}

impl Program {
    pub(in super::super) fn compile(
        heap: &mut Heap,
        pattern: &str,
        caseless: bool,
        mode: super::Mode,
    ) -> std::result::Result<Self, BuildError> {
        let _scanner = admission::scan(heap, pattern)?;
        let startup = startup_settings(pattern);
        let mut program = Self {
            not_empty: startup.not_empty,
            not_empty_atstart: startup.not_empty_atstart,
            ..Self::default()
        };
        let mut at = 0;
        while at < startup.end {
            if let Some(Ok((_, kind, value))) = parse_limit(&pattern[at..]) {
                let slot = &mut program.limits[[0, 1, 1, 2][kind]];
                *slot = Some(value);
            }
            at += super::startup_verb(&pattern[at..])
                .ok_or(BuildError::Syntax)?
                .0;
        }
        let (mut tokens, _, _) = scan_controls(pattern);
        let mut source = String::new();
        let mut from = 0;
        for t in &tokens {
            source.push_str(&pattern[from..t.start]);
            // The parser rejects quantified verbs. A zero-width assertion
            // keeps ACCEPT inside a repeatable concat without a capture.
            source.push_str(
                if t.kind == Verb::CodeUnit && mode != super::Mode::Unicode {
                    "(?s:.)"
                } else if matches!(t.kind, Verb::Accept | Verb::CodeUnit) {
                    "(?:(?=)(*FAIL))"
                } else {
                    "(*FAIL)"
                },
            );
            from = t.end;
        }
        source.push_str(&pattern[from..]);
        let (mut source, _source_charge) = super::prepare(heap, &source, caseless, mode)?;
        if caseless {
            source.insert_str(0, "(?i)");
        }
        if source.len() > 32 * 1024 {
            return Err(BuildError::Syntax);
        }
        let _parser = admission::tree(heap, &source)?;
        let tree = Expr::parse_tree(&source).map_err(|_| BuildError::Syntax)?;
        // A repeat emits at most four ops in addition to its child.
        // Allow for geometric growth of code, names and literal data.
        let op_count = (4 * source.len() + 4).min(8192);
        let bytes = 4 * op_count * size_of::<Op>()
            + 4 * (source.len() + 4) * size_of::<Option<String>>()
            + 4 * pattern.len();
        program._code_charge = Some(heap.reserve_workspace(bytes)?);
        if tree.contains_subroutines {
            return Err(BuildError::Syntax);
        }
        if mode != super::Mode::Unicode {
            tokens.retain(|t| t.kind != Verb::CodeUnit);
        }
        program.code_units = tokens.iter().any(|t| t.kind == Verb::CodeUnit);
        let mut verbs = tokens.into_iter();
        program.names.push(None);
        program.emit(heap, &tree.expr, &mut verbs, 0, 0)?;
        if verbs.next().is_some() || program.code.len() > 8192 {
            return Err(BuildError::Syntax);
        }
        for (name, group) in tree.named_groups {
            *program.names.get_mut(group).ok_or(BuildError::Syntax)? = Some(name);
        }
        if !startup.no_start_opt {
            program.first = program.first_atom();
            // Skip optional bodies and zero-width assertions when finding a
            // required literal. An ACCEPT can bypass the ordinary suffix.
            if !program
                .code
                .iter()
                .any(|op| matches!(op, Op::Verb(Verb::Accept, ..)))
            {
                let mut pc = 0;
                while let Some(op) = program.code.get(pc) {
                    match op {
                        Op::Split(..) | Op::IfMissing(..) => break,
                        Op::Enter(_, after, _)
                        | Op::Loop {
                            lo: 0, exit: after, ..
                        } => {
                            pc = *after;
                            continue;
                        }
                        Op::Literal(text) => {
                            program.minimum += text.len();
                            program.last = text.chars().next_back();
                        }
                        _ => {}
                    }
                    pc += 1;
                }
            }
        }
        Ok(program)
    }

    fn first_atom(&self) -> Option<usize> {
        let mut i = 0;
        while let Some(op) = self.code.get(i) {
            match op {
                Op::Open(_)
                | Op::Reset(_)
                | Op::Loop { lo: 1.., .. }
                | Op::Verb(
                    Verb::Mark | Verb::Commit | Verb::Prune | Verb::Skip | Verb::Then,
                    _,
                    _,
                ) => i += 1,
                Op::Enter(Region::Positive, after, 0) => i = *after,
                Op::Split(alt, _) => {
                    // Both alternatives must require the same first literal.
                    if let (Some(Op::Literal(a)), Some(Op::Literal(b))) =
                        (self.code.get(i + 1), self.code.get(*alt))
                        && a == b
                    {
                        return Some(i + 1);
                    }
                    return None;
                }
                Op::Literal(_) | Op::Atom(..) => return Some(i),
                _ => return None,
            }
        }
        None
    }

    fn emit(
        &mut self,
        heap: &mut Heap,
        expr: &Expr,
        verbs: &mut std::vec::IntoIter<super::ScannedControl>,
        depth: usize,
        scope: usize,
    ) -> std::result::Result<(), BuildError> {
        if depth > 48 || self.code.len() >= 8192 {
            return Err(BuildError::Syntax);
        }
        let next = depth + 1;
        match expr {
            Expr::Empty => {}
            Expr::Concat(parts) => {
                for e in parts {
                    self.emit(heap, e, verbs, next, scope)?
                }
            }
            Expr::Alt(parts) => {
                let id = self.code.len() + 1;
                let mut jumps = Vec::new();
                for (i, e) in parts.iter().enumerate() {
                    let split = self.code.len();
                    if i + 1 < parts.len() {
                        // IDs increase in lexical preorder. A THEN in a final
                        // branch can fall back to a still-open enclosing choice,
                        // skipping repeat exits and already completed inner groups.
                        self.code.push(Op::Split(0, id));
                    }
                    self.emit(heap, e, verbs, next, id)?;
                    if i + 1 < parts.len() {
                        jumps.push(self.code.len());
                        self.code.push(Op::Jump(0));
                        self.code[split] = Op::Split(self.code.len(), id);
                    }
                }
                for pc in jumps {
                    self.code[pc] = Op::Jump(self.code.len());
                }
            }
            Expr::Group(e) => {
                let n = self.names.len();
                self.names.push(None);
                self.code.push(Op::Open(n));
                self.emit(heap, e, verbs, next, scope)?;
                self.code.push(Op::Close(n));
            }
            Expr::Repeat {
                child,
                lo,
                hi,
                greedy,
            } => {
                let slot = self.repeats;
                self.repeats += 1;
                self.code.push(Op::Reset(slot));
                let pc = self.code.len();
                self.code.push(Op::Jump(0));
                self.repeat_depth += 1;
                self.emit(heap, child, verbs, next, scope)?;
                self.repeat_depth -= 1;
                self.code.push(Op::Jump(pc));
                self.code[pc] = Op::Loop {
                    slot,
                    lo: *lo,
                    hi: *hi,
                    greedy: *greedy,
                    exit: self.code.len(),
                    group: matches!(**child, Expr::Group(_) | Expr::Concat(_) | Expr::Alt(_)),
                    retry: self.repeat_depth > 0
                        && matches!(
                            **child,
                            Expr::Literal { .. } | Expr::Any { .. } | Expr::Delegate { .. }
                        ),
                };
            }
            Expr::LookAround(e, LookAround::LookAhead) if matches!(**e, Expr::Empty) => {}
            // The dialect expands $ to a lookahead for one optional final
            // newline. This is one anchor, not another PCRE match frame.
            Expr::LookAround(e, LookAround::LookAhead) if is_final_end(e) => {
                self.code.push(Op::FinalEnd)
            }
            Expr::LookAround(e, _) | Expr::AtomicGroup(e) => {
                let (region, behind) = match expr {
                    Expr::LookAround(_, LookAround::LookAhead) => (Region::Positive, 0),
                    Expr::LookAround(_, LookAround::LookAheadNeg) => (Region::Negative, 0),
                    Expr::LookAround(_, LookAround::LookBehind) => {
                        (Region::Positive, width(e, next).ok_or(BuildError::Syntax)?)
                    }
                    Expr::LookAround(_, LookAround::LookBehindNeg) => {
                        (Region::Negative, width(e, next).ok_or(BuildError::Syntax)?)
                    }
                    _ => (Region::Atomic, 0),
                };
                let pc = self.code.len();
                self.code.push(Op::Jump(0));
                self.emit(heap, e, verbs, next, scope)?;
                self.code.push(Op::Leave);
                self.code[pc] = Op::Enter(region, self.code.len(), behind);
            }
            Expr::Conditional {
                condition,
                true_branch,
                false_branch,
            } => {
                let test = self.code.len();
                self.code.push(Op::Jump(0));
                let group = match **condition {
                    Expr::BackrefExistsCondition { group, .. } => Some(group),
                    Expr::LookAround(..) => {
                        self.emit(heap, condition, verbs, next, 0)?;
                        self.code.push(Op::Seal);
                        None
                    }
                    _ => return Err(BuildError::Syntax),
                };
                self.emit(heap, true_branch, verbs, next, scope)?;
                let jump = self.code.len();
                self.code.push(Op::Jump(0));
                self.code[test] = match group {
                    Some(group) => Op::IfMissing(group, self.code.len()),
                    None => Op::Split(self.code.len(), 0),
                };
                self.emit(heap, false_branch, verbs, next, scope)?;
                self.code[jump] = Op::Jump(self.code.len());
            }
            Expr::BacktrackingControlVerb(_) => {
                let t = verbs.next().ok_or(BuildError::Syntax)?;
                self.code.push(Op::Verb(t.kind, t.name, scope));
            }
            Expr::KeepOut => self.code.push(Op::Keep),
            Expr::ContinueFromPreviousMatchEnd => self.code.push(Op::Anchor),
            Expr::Backref {
                group,
                casei: false,
            } => self.code.push(Op::Backref(*group)),
            Expr::Literal { val, casei: false } => self.code.push(Op::Literal(val.clone())),
            Expr::Any { .. }
            | Expr::Literal { .. }
            | Expr::Delegate { .. }
            | Expr::Assertion(
                Assertion::StartText
                | Assertion::EndText
                | Assertion::StartLine { .. }
                | Assertion::EndLine { .. },
            ) => {
                let mut source = String::new();
                expr.to_str(&mut source, 0);
                self.atoms += 1;
                if self.atoms > 32 {
                    return Err(BuildError::Syntax);
                }
                let regex = Delegate::atom(heap, &source)?.map_err(|_| BuildError::Syntax)?;
                self.code
                    .push(Op::Atom(Box::new(regex), Interior::for_atom(expr)));
            }
            _ => return Err(BuildError::Syntax),
        }
        Ok(())
    }
    fn atom(op: &Op, text: &str, pos: usize, origin: usize) -> Result<Option<usize>> {
        match op {
            Op::Literal(s) => Ok(text.as_bytes()[pos..]
                .starts_with(s.as_bytes())
                .then_some(pos + s.len())),
            Op::Atom(re, interior) => {
                // The VM delegates only an individual scalar or an anchor.
                // A dot/property following \C on a continuation tests the
                // standalone byte with opcode-specific advancement. Use a
                // bounded window to preserve start/end and newline context.
                if !text.is_char_boundary(pos) {
                    let end = match interior {
                        Interior::Literal => return Ok(None),
                        Interior::Byte => pos + 1,
                        Interior::Scalar => text.ceil_char_boundary(pos),
                    };
                    let mut window = [0; 4];
                    let before = usize::from(pos > origin);
                    window[0] = b'x';
                    let width = char::from(text.as_bytes()[pos])
                        .encode_utf8(&mut window[before..])
                        .len();
                    let mut len = before + width;
                    if let Some(&next) = text.as_bytes().get(end) {
                        window[len] = if next == b'\n' { next } else { b'x' };
                        len += 1;
                    }
                    let view = std::str::from_utf8(&window[..len]).map_err(|_| MATCH)?;
                    let found = re
                        .find_input(RegexInput::new(view).from_pos(before).anchored(true))
                        .map_err(|_| MATCH)?;
                    return Ok(found.map(|m| if m.end() == before { pos } else { end }));
                }
                let base = if pos == origin { origin } else { 0 };
                re.find_input(
                    RegexInput::new(&text[base..])
                        .from_pos(pos - base)
                        .anchored(true),
                )
                .map(|m| m.map(|m| base + m.end()))
                .map_err(|_| MATCH)
            }
            _ => Ok(None),
        }
    }

    fn charge(&self, s: &mut State, calls: &mut usize) -> Result<()> {
        *calls += 1;
        s.depth += 1;
        if self.limits[0].is_some_and(|n| *calls > n as usize) {
            return Err(MATCH);
        }
        if self.limits[1].is_some_and(|n| s.depth > n as usize) {
            return Err(DEPTH);
        }
        // PCRE2-8 uses a base frame plus two PCRE2_SIZE offsets per capture.
        if self.limits[2].is_some_and(|n| {
            (s.depth as u64) * (128 + 16 * (self.names.len() - 1) as u64) > u64::from(n) * 1024
        }) {
            return Err(HEAP);
        }
        Ok(())
    }

    /// Keep absolute byte offsets even for a fresh suffix beginning in
    /// the middle of a UTF-8 scalar. No invalid str slice is constructed.
    pub(in super::super) fn run_from(
        &self,
        heap: &mut Heap,
        text: &str,
        start: usize,
        origin: usize,
    ) -> std::result::Result<Option<Captures>, RunError> {
        if start > text.len() || origin > start {
            return Ok(None);
        }
        if self.limits[2] == Some(0) {
            return Err(HEAP.into());
        }
        heap.check_numerical_limits()?;
        let mut steps = MAX_STEPS;
        let mut _frame_charge = None;
        let mut stack = Vec::new();
        let state_bytes = (self.names.len() + self.repeats) * size_of::<Span>();
        let state_charge = heap.reserve_workspace(state_bytes)?;
        let frame_bytes = size_of::<Frame>() + state_bytes;
        // Bound both peak space (including Vec growth) and cumulative work
        // for copies of large states, independent of the requested limits.
        let max_frames = WORKSPACE / 2 / frame_bytes;
        let copy_cost = frame_bytes / 128;
        let last = if let Some(c) = self.last {
            let boundary = text.ceil_char_boundary(start);
            let Some(i) = text[boundary..].rfind(c) else {
                return Ok(None);
            };
            boundary + i
        } else {
            text.len()
        };
        let mut at = start;
        'search: while at <= last && text.len() - at >= self.minimum {
            let mut advance = if at < text.len() {
                text.ceil_char_boundary(at + 1)
            } else {
                text.len() + 1
            };
            steps = steps.checked_sub(1).ok_or(MATCH)?;
            if let Some(i) = self.first
                && Self::atom(&self.code[i], text, at, origin)?.is_none()
            {
                at = advance;
                continue;
            }
            steps = steps.checked_sub(copy_cost).ok_or(MATCH)?;
            let mut s = State {
                pc: 0,
                pos: at,
                captures: vec![(UNSET, UNSET); self.names.len()],
                counters: vec![(0, UNSET); self.repeats],
                depth: 0,
                region: None,
            };
            s.captures[0].0 = at;
            let mut calls = 0;
            self.charge(&mut s, &mut calls)?;
            self.charge(&mut s, &mut calls)?;
            stack.clear();
            loop {
                steps = steps.checked_sub(1).ok_or(MATCH)?;
                if stack.len() >= max_frames {
                    return Err(HEAP.into());
                }
                // Each instruction can push at most one frame. Reserve
                // before cloning captures and counters, retaining the old
                // allocation until the new stack capacity is installed.
                if stack.len() == stack.capacity() {
                    let count = (stack.len() * 2).max(4).min(max_frames);
                    let charge = heap.reserve_workspace(count * frame_bytes)?;
                    stack
                        .try_reserve_exact(count - stack.len())
                        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                    _frame_charge = Some(charge);
                }
                if steps.is_multiple_of(1024) {
                    heap.check_numerical_limits()?;
                }
                let pc = s.pc;
                s.pc += 1;
                let mut fail = false;
                let mut accept = false;
                match self.code.get(pc) {
                    None => accept = true,
                    Some(op) => match op {
                        Op::Literal(_) | Op::Atom(..) => {
                            if let Some(end) = Self::atom(op, text, s.pos, origin)? {
                                s.pos = end;
                            } else {
                                fail = true;
                            }
                        }
                        Op::Keep => s.captures[0].0 = s.pos,
                        Op::Anchor => fail = s.pos != start,
                        Op::FinalEnd => fail = !matches!(&text.as_bytes()[s.pos..], b"" | b"\n"),
                        Op::Open(g) => {
                            self.charge(&mut s, &mut calls)?;
                            s.captures[*g] = (s.pos, UNSET);
                        }
                        Op::Close(g) => s.captures[*g].1 = s.pos,
                        Op::Jump(target) => s.pc = *target,
                        Op::Split(target, id) => {
                            steps = steps.checked_sub(copy_cost).ok_or(MATCH)?;
                            let mut other = s.clone();
                            other.pc = *target;
                            stack.push(Frame::Resume(other, *id));
                        }
                        Op::Seal => {
                            stack.pop();
                        }
                        Op::IfMissing(g, target) => {
                            if s.captures.get(*g).is_none_or(|c| c.1 == UNSET) {
                                s.pc = *target;
                            }
                        }
                        Op::Backref(g) => {
                            if let Some(&(a, b)) = s.captures.get(*g)
                                && b != UNSET
                                && a <= b
                            {
                                steps = steps.checked_sub((b - a) / 64).ok_or(MATCH)?;
                                if text.as_bytes()[s.pos..].starts_with(&text.as_bytes()[a..b]) {
                                    s.pos += b - a;
                                } else {
                                    fail = true;
                                }
                            } else {
                                fail = true;
                            }
                        }
                        Op::Enter(kind, after, behind) => {
                            steps = steps.checked_sub(copy_cost).ok_or(MATCH)?;
                            let mut saved = s.clone();
                            saved.pc = *after;
                            s.region = Some(stack.len());
                            stack.push(Frame::Region(saved, *kind));
                            self.charge(&mut s, &mut calls)?;
                            if *behind > 0 {
                                steps = steps.checked_sub(*behind).ok_or(MATCH)?;
                                if let Some((i, _)) = text[..text.ceil_char_boundary(s.pos)]
                                    .char_indices()
                                    .rev()
                                    .nth(*behind - 1)
                                    .filter(|(i, _)| *i >= origin)
                                {
                                    s.pos = i;
                                } else {
                                    fail = true;
                                }
                            }
                        }
                        Op::Leave => fail = !leave(&mut s, &mut stack),
                        Op::Reset(slot) => s.counters[*slot] = (0, UNSET),
                        Op::Loop {
                            slot,
                            lo,
                            hi,
                            greedy,
                            exit,
                            group,
                            retry,
                        } => {
                            let (n, prev) = s.counters[*slot];
                            if n >= *hi || (n >= *lo && s.pos == prev) {
                                s.pc = *exit;
                                continue;
                            }
                            if *group && (n > 0 || *lo == 0) {
                                self.charge(&mut s, &mut calls)?;
                            }
                            s.counters[*slot] = (n + 1, s.pos);
                            if n >= *lo {
                                steps = steps.checked_sub(copy_cost).ok_or(MATCH)?;
                                let mut other = s.clone();
                                if *greedy {
                                    other.pc = *exit;
                                } else {
                                    s.pc = *exit;
                                }
                                // A non-possessive inner atom calls the
                                // continuation once per length above its
                                // mandatory minimum, when that path is tried.
                                let id = if *retry && n > *lo { UNSET } else { 0 };
                                stack.push(Frame::Resume(other, id));
                            }
                        }
                        Op::Verb(kind, name, scope) => match kind {
                            Verb::CodeUnit => {
                                if s.pos < text.len() {
                                    s.pos += 1
                                } else {
                                    fail = true
                                }
                            }
                            Verb::Fail => fail = true,
                            Verb::Accept => {
                                // ACCEPT commits the innermost assertion, or
                                // the whole match when outside any assertion.
                                while let Some(index) = s.region {
                                    if !matches!(stack[index], Frame::Region(_, Region::Atomic)) {
                                        break;
                                    }
                                    leave(&mut s, &mut stack);
                                }
                                if let Some(index) = s.region {
                                    if let Frame::Region(saved, _) = &stack[index] {
                                        for (span, old) in
                                            s.captures.iter_mut().zip(&saved.captures)
                                        {
                                            if span != old && span.0 != UNSET && span.1 == UNSET {
                                                span.1 = s.pos;
                                            }
                                        }
                                    }
                                    fail = !leave(&mut s, &mut stack);
                                } else {
                                    accept = true;
                                }
                            }
                            Verb::Mark => stack.push(Frame::Mark(pc, s.pos)),
                            Verb::Skip => {
                                let target = if name.is_some() {
                                    steps = steps.checked_sub(stack.len()).ok_or(MATCH)?;
                                    stack.iter().rev().find_map(|f|match f {
                                        Frame::Mark(i,pos) if matches!(&self.code[*i],Op::Verb(_,label,_) if label==name)=>Some(*pos),
                                        _=>None,
                                    })
                                } else {
                                    Some(s.pos)
                                };
                                if let Some(pos) = target {
                                    stack.push(Frame::Cut(*kind, pos));
                                }
                            }
                            _ => stack.push(Frame::Cut(*kind, *scope)),
                        },
                    },
                }
                if accept {
                    if s.pos >= s.captures[0].0
                        && (s.pos != s.captures[0].0
                            || !(self.not_empty || self.not_empty_atstart && at == start))
                    {
                        for span in &mut s.captures {
                            if span.0 != UNSET && span.1 == UNSET {
                                span.1 = s.pos;
                            }
                        }
                        return Ok(Some(Captures {
                            spans: s.captures,
                            _state: state_charge,
                        }));
                    }
                    fail = true;
                }
                if !fail {
                    continue;
                }
                let mut cut = None;
                let mut resumed = false;
                while let Some(frame) = stack.pop() {
                    match frame {
                        Frame::Resume(saved, id)
                            if cut.is_none()
                                || matches!(cut, Some((Verb::Then, scope)) if id != 0 && id <= scope) =>
                        {
                            s = saved;
                            resumed = true;
                            if id == UNSET {
                                self.charge(&mut s, &mut calls)?;
                            } else if id != 0 {
                                calls += 1;
                                if self.limits[0].is_some_and(|n| calls > n as usize) {
                                    return Err(MATCH.into());
                                }
                            }
                            break;
                        }
                        Frame::Cut(kind, target) if cut.is_none() => cut = Some((kind, target)),
                        Frame::Region(saved, Region::Negative) => {
                            s = saved;
                            resumed = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if !resumed {
                    match cut {
                        Some((Verb::Commit, _)) => return Ok(None),
                        Some((Verb::Skip, pos)) if pos > at => advance = pos,
                        _ => {}
                    }
                    at = advance;
                    continue 'search;
                }
            }
        }
        Ok(None)
    }
}

fn leave(s: &mut State, stack: &mut Vec<Frame>) -> bool {
    let Some(i) = s.region else { return false };
    stack.truncate(i + 1);
    let Some(Frame::Region(saved, kind)) = stack.pop() else {
        return false;
    };
    s.region = saved.region;
    s.pc = saved.pc;
    if kind != Region::Atomic {
        s.pos = saved.pos;
    }
    kind != Region::Negative
}

fn is_final_end(e: &Expr) -> bool {
    let Expr::Concat(parts) = e else { return false };
    matches!(parts.as_slice(), [Expr::Repeat{child,lo:0,hi:1,..},Expr::Assertion(Assertion::EndText)]
        if matches!(child.as_ref(),Expr::Literal{val,..} if val=="\n"))
}

fn width(e: &Expr, depth: usize) -> Option<usize> {
    if depth > 48 {
        return None;
    }
    match e {
        Expr::Literal { val, .. } => Some(val.chars().count()),
        Expr::Delegate { .. } | Expr::Any { .. } => Some(1),
        Expr::Empty
        | Expr::Assertion(_)
        | Expr::BacktrackingControlVerb(_)
        | Expr::LookAround(..) => Some(0),
        Expr::Concat(parts) => parts
            .iter()
            .try_fold(0usize, |n, e| n.checked_add(width(e, depth + 1)?)),
        Expr::Group(e) => width(e, depth + 1),
        Expr::Repeat { child, lo, hi, .. } if lo == hi => width(child, depth + 1)?
            .checked_mul(*lo)
            .filter(|n| *n <= 255),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pattern: &str, text: &str) -> Result<Option<Vec<Span>>> {
        Program::compile(
            &mut Heap::new(),
            pattern,
            false,
            super::super::Mode::Unicode,
        )
        .expect("valid control program")
        .run_from(&mut Heap::new(), text, 0, 0)
        .map(|m| m.map(|captures| captures.spans))
        .map_err(|err| match err {
            RunError::Limit(reason) => reason,
            RunError::Session(error) => panic!("unexpected session error {error:?}"),
        })
    }

    #[test]
    fn backtracking_frame_denial_releases_tags_and_allows_retry() {
        let mut heap = Heap::new();
        let re = Program::compile(
            &mut heap,
            "(*LIMIT_MATCH=100000)(a)+",
            false,
            super::super::Mode::Unicode,
        )
        .unwrap();
        let baseline = heap.payload_bytes();
        let cap = baseline + 4096;
        heap.limits.memory_cap_bytes = Some(cap);
        assert!(matches!(
            re.run_from(&mut heap, &"a".repeat(512), 0, 0),
            Err(RunError::Session(EvalError::TypeError(
                "memory limit exceeded"
            )))
        ));
        assert_eq!(heap.payload_bytes(), baseline);
        assert!(!heap.limits.memory_cap_tripped);
        let found = re.run_from(&mut heap, "aa", 0, 0).ok().flatten().unwrap();
        assert_eq!(found[0], (0, 2));
        assert!(heap.payload_bytes() > baseline);
        drop(found);
        assert_eq!(heap.payload_bytes(), baseline);
        assert_eq!(heap.limits.memory_cap_bytes, Some(cap));
    }

    #[test]
    fn cuts_preserve_enclosing_choices_and_mark_visibility() {
        assert_eq!(run("a(*PRUNE)z|ab", "ab"), Ok(None));
        assert_eq!(run("(?:x|a(*THEN)z)|ab", "ab"), Ok(Some(vec![(0, 2)])));
        assert_eq!(
            run("a(*MARK:x)b(*SKIP:x)(*F)|.", "ab"),
            Ok(Some(vec![(1, 2)]))
        );
        assert_eq!(
            run("(?>a(*MARK:x)b)(*SKIP:x)(*F)|.", "ab"),
            Ok(Some(vec![(0, 1)]))
        );
        assert_eq!(run("(*COMMIT)a.c", "xyaacaabc"), Ok(Some(vec![(2, 5)])));
        assert_eq!(run("(*NO_START_OPT)(*COMMIT)a.c", "xyaacaabc"), Ok(None));
    }

    #[test]
    fn accept_closes_only_captures_in_the_current_assertion() {
        assert_eq!(
            run("(?=(a(*ACCEPT)b))ab", "ab"),
            Ok(Some(vec![(0, 2), (0, 1)]))
        );
        assert_eq!(run("(?!a(*ACCEPT)b)a", "ab"), Ok(None));
        assert_eq!(run("a(*ACCEPT)??b", "ab"), Ok(Some(vec![(0, 2)])));
        assert_eq!(
            run("(a)?(?(1)b(*ACCEPT)|x)c", "ab"),
            Ok(Some(vec![(0, 2), (0, 1)]))
        );
        assert_eq!(run("(?(?=a)a(*ACCEPT)|b)c", "ab"), Ok(Some(vec![(0, 1)])));
    }

    #[test]
    fn limits_are_checked_before_more_choices_are_allocated() {
        assert_eq!(run("(*LIMIT_MATCH=1)a", "b"), Ok(None));
        assert_eq!(run("(*LIMIT_MATCH=1)a", "a"), Err(MATCH));
        assert_eq!(run("(*LIMIT_DEPTH=3)(a)+", "a"), Err(DEPTH));
        assert_eq!(run("(*LIMIT_RECURSION=3)(a)+", "a"), Err(DEPTH));
        assert_eq!(run("(*LIMIT_HEAP=0)a", "b"), Err(HEAP));
        assert_eq!(run("(*LIMIT_MATCH=20)(a+)+$", "aaaaaaaaaa!"), Err(MATCH));
        assert_eq!(
            run("(*LIMIT_DEPTH=0)(*LIMIT_DEPTH=3)a", "a"),
            Ok(Some(vec![(0, 1)]))
        );
        let deep = format!("{}a(*ACCEPT){}", "(".repeat(128), ")".repeat(128));
        assert!(
            Program::compile(&mut Heap::new(), &deep, false, super::super::Mode::Unicode).is_err()
        );
    }
}
