//! Bounded backtracking for PCRE controls, variable-length script runs,
//! restricted caseless backreferences, and recursive subroutines that cannot
//! be expressed as a flat backend rewrite. Only the compiler walks the AST
//! recursively. At run time choices, assertions, cuts, marks and subroutine
//! call frames share an explicit heap-budgeted stack.
use super::super::admission::{self, BuildError, Delegate};
use super::{
    ControlVerb as Verb,
    flags::{Flags, parse_flags},
    layout,
    lexical::{quote_end, scalar_end},
    parse_limit, restricted, scan_class, script_run, script_run_opener, startup_settings,
};
use fancy_regex::{Assertion, Expr, LookAround, RegexInput};
use r_core::{
    eval::EvalError,
    heap::{Heap, WorkspaceCharge},
};
use std::collections::BTreeMap;
use std::rc::Rc;

const WORKSPACE: usize = 4 * 1024 * 1024;
const MAX_STEPS: usize = 1_000_000;
const MAX_CALL_DEPTH: usize = 512;
const MATCH: &str = "match limit exceeded";
const DEPTH: &str = "matching depth limit exceeded";
const HEAP: &str = "heap limit exceeded";
const RECURSE_LOOP: &str = "nested recursion at the same subject position";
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Atomic,
    Positive,
    Negative,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackrefMode {
    Exact,
    Caseless,
    Restricted,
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
    Backref(usize, BackrefMode),
    Call(usize),
    ScriptMark(usize),
    ScriptCheck(usize),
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

enum PendingTarget {
    Number(usize),
    Name(String),
}

enum RawToken {
    Verb(Verb, Option<String>),
    Call(PendingTarget),
    Backref(PendingTarget, BackrefMode),
    ScriptMark(usize),
    ScriptCheck(usize),
    DefineOpen,
    DefineClose,
}

enum Token {
    Verb(Verb, Option<String>),
    Call(usize),
    Backref(usize, BackrefMode),
    ScriptMark(usize),
    ScriptCheck(usize),
    DefineOpen,
    DefineClose,
}

#[derive(Clone, Copy)]
enum ScopeKind {
    Normal,
    ScriptRun { slot: usize },
    Define,
}

#[derive(Clone, Copy)]
struct LowerScope {
    flags: Flags,
    kind: ScopeKind,
}

fn parse_name(source: &str, start: usize, close: u8) -> Option<usize> {
    let mut end = start;
    for ch in source[start..].chars() {
        if ch != '_' && !ch.is_alphanumeric() {
            break;
        }
        if end == start && ch.is_ascii_digit() {
            return None;
        }
        end += ch.len_utf8();
    }
    (end > start && source.as_bytes().get(end) == Some(&close)).then_some(end)
}

fn resolve_target(
    target: PendingTarget,
    group_count: usize,
    names: &BTreeMap<String, usize>,
    allow_zero: bool,
) -> std::result::Result<usize, BuildError> {
    match target {
        PendingTarget::Number(n) => {
            if (n == 0 && !allow_zero) || n > group_count {
                return Err(BuildError::Syntax);
            }
            Ok(n)
        }
        PendingTarget::Name(name) => names.get(&name).copied().ok_or(BuildError::Syntax),
    }
}

/// Lower control verbs, variable-length script runs, `(?(DEFINE)...)`,
/// subroutine calls, and backreferences into `(*FAIL)` placeholders plus
/// a lexical token stream before dialect preparation and AST parsing.
fn lower_for_vm(
    pattern: &str,
    caseless: bool,
    mode: super::Mode,
) -> std::result::Result<(String, Vec<Token>, usize, bool), BuildError> {
    let startup = startup_settings(pattern);
    let bytes = pattern.as_bytes();
    let mut out = String::with_capacity(pattern.len() + 32);
    out.push_str(&pattern[..startup.end]);
    let mut raw_tokens = Vec::new();
    let mut names = BTreeMap::new();
    let mut scopes: Vec<LowerScope> = Vec::new();
    let mut flags = Flags::new(caseless);
    let mut group_count = 0usize;
    let mut script_slots = 0usize;
    let mut has_code_units = false;
    let mut i = startup.end;

    while i < bytes.len() {
        let rest = &pattern[i..];
        if flags.extended() && bytes[i] == b'#' {
            let end = rest.find('\n').map_or(pattern.len(), |n| i + n);
            out.push_str(&pattern[i..end]);
            i = end;
            continue;
        }
        match bytes[i] {
            b'[' => {
                let end = scan_class(bytes, i).map_err(|_| BuildError::Syntax)?;
                out.push_str(&pattern[i..end]);
                i = end;
            }
            b'\\' => {
                if rest.starts_with(r"\Q") {
                    let (_, next) = quote_end(pattern, i + 2);
                    out.push_str(&pattern[i..next]);
                    i = next;
                    continue;
                }
                if bytes.get(i + 1) == Some(&b'C') {
                    if mode != super::Mode::Unicode {
                        out.push_str("(?s:.)");
                    } else {
                        has_code_units = true;
                        out.push_str("(?:(?=)(*FAIL))");
                        raw_tokens.push(RawToken::Verb(Verb::CodeUnit, None));
                    }
                    i += 2;
                    continue;
                }
                if let Some((len, target, call)) = layout::reference(rest) {
                    let resolved = if let Some(rel) = target.strip_prefix('-') {
                        let n = rel.parse::<usize>().map_err(|_| BuildError::Syntax)?;
                        let id = (group_count + 1)
                            .checked_sub(n)
                            .filter(|&id| id > 0)
                            .ok_or(BuildError::Syntax)?;
                        PendingTarget::Number(id)
                    } else if let Some(rel) = target.strip_prefix('+') {
                        let n = rel.parse::<usize>().map_err(|_| BuildError::Syntax)?;
                        if n == 0 {
                            return Err(BuildError::Syntax);
                        }
                        let id = group_count.checked_add(n).ok_or(BuildError::Syntax)?;
                        PendingTarget::Number(id)
                    } else if let Ok(n) = target.parse::<usize>() {
                        PendingTarget::Number(n)
                    } else {
                        PendingTarget::Name(target.to_owned())
                    };
                    out.push_str("(?:(?=)(*FAIL))");
                    if call {
                        raw_tokens.push(RawToken::Call(resolved));
                    } else {
                        let bmode = if flags.restricted() {
                            BackrefMode::Restricted
                        } else if flags.caseless() {
                            BackrefMode::Caseless
                        } else {
                            BackrefMode::Exact
                        };
                        raw_tokens.push(RawToken::Backref(resolved, bmode));
                    }
                    i += len;
                    continue;
                }
                let Some(&escaped) = bytes.get(i + 1) else {
                    return Err(BuildError::Syntax);
                };
                if escaped.is_ascii_digit() {
                    let n = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
                    let id = rest[1..1 + n].parse::<usize>().unwrap_or(usize::MAX);
                    if escaped == b'0' || (n >= 2 && id > group_count && escaped <= b'7') {
                        let digits = rest[1..]
                            .bytes()
                            .take(3)
                            .take_while(|b| *b <= b'7' && b.is_ascii_digit())
                            .count();
                        let end = i + 1 + digits;
                        let value = u32::from_str_radix(&pattern[i + 1..end], 8)
                            .map_err(|_| BuildError::Syntax)?;
                        out.push_str(&format!(r"\x{{{value:x}}}"));
                        i = end;
                    } else {
                        let bmode = if flags.restricted() {
                            BackrefMode::Restricted
                        } else if flags.caseless() {
                            BackrefMode::Caseless
                        } else {
                            BackrefMode::Exact
                        };
                        out.push_str("(?:(?=)(*FAIL))");
                        raw_tokens.push(RawToken::Backref(PendingTarget::Number(id), bmode));
                        i += 1 + n;
                    }
                    continue;
                }
                if escaped == b'k'
                    && let Some(close) = match bytes.get(i + 2) {
                        Some(b'<') => Some(b'>'),
                        Some(b'{') => Some(b'}'),
                        Some(b'\'') => Some(b'\''),
                        _ => None,
                    }
                {
                    let end = parse_name(pattern, i + 3, close).ok_or(BuildError::Syntax)?;
                    let name = pattern[i + 3..end].to_owned();
                    let bmode = if flags.restricted() {
                        BackrefMode::Restricted
                    } else if flags.caseless() {
                        BackrefMode::Caseless
                    } else {
                        BackrefMode::Exact
                    };
                    out.push_str("(?:(?=)(*FAIL))");
                    raw_tokens.push(RawToken::Backref(PendingTarget::Name(name), bmode));
                    i = end + 1;
                    continue;
                }
                let next = scalar_end(pattern, i + 1);
                out.push_str(&pattern[i..next]);
                i = next;
            }
            b'(' => {
                if rest.starts_with("(?#") {
                    let end = rest
                        .find(')')
                        .map(|n| i + n + 1)
                        .ok_or(BuildError::Syntax)?;
                    out.push_str(&pattern[i..end]);
                    i = end;
                    continue;
                }
                if let Some((len, kind, name)) = super::control_verb_parts(rest) {
                    if kind == Verb::Accept {
                        out.push_str("(?:(?=)(*FAIL))");
                    } else {
                        out.push_str("(*FAIL)");
                    }
                    raw_tokens.push(RawToken::Verb(kind, name.map(str::to_owned)));
                    i += len;
                    continue;
                }
                if let Some((prefix_len, atomic)) = script_run_opener(rest) {
                    let slot = script_slots;
                    script_slots += 1;
                    scopes.push(LowerScope {
                        flags,
                        kind: ScopeKind::ScriptRun { slot },
                    });
                    if atomic {
                        out.push_str("(?:(*FAIL)(?>");
                    } else {
                        out.push_str("(?:(*FAIL)(?:");
                    }
                    raw_tokens.push(RawToken::ScriptMark(slot));
                    i += prefix_len;
                    continue;
                }
                if rest.starts_with("(?(DEFINE)") {
                    scopes.push(LowerScope {
                        flags,
                        kind: ScopeKind::Define,
                    });
                    out.push_str("(?:(*FAIL)(?:");
                    raw_tokens.push(RawToken::DefineOpen);
                    i += "(?(DEFINE)".len();
                    continue;
                }
                if rest.starts_with("(?R)") {
                    out.push_str("(?:(?=)(*FAIL))");
                    raw_tokens.push(RawToken::Call(PendingTarget::Number(0)));
                    i += 4;
                    continue;
                }
                if rest.starts_with("(?P=") {
                    let end = parse_name(pattern, i + 4, b')').ok_or(BuildError::Syntax)?;
                    let name = pattern[i + 4..end].to_owned();
                    let bmode = if flags.restricted() {
                        BackrefMode::Restricted
                    } else if flags.caseless() {
                        BackrefMode::Caseless
                    } else {
                        BackrefMode::Exact
                    };
                    out.push_str("(?:(?=)(*FAIL))");
                    raw_tokens.push(RawToken::Backref(PendingTarget::Name(name), bmode));
                    i = end + 1;
                    continue;
                }
                if let Some((len, target, true)) = layout::reference(rest) {
                    let resolved = if let Some(rel) = target.strip_prefix('-') {
                        let n = rel.parse::<usize>().map_err(|_| BuildError::Syntax)?;
                        let id = (group_count + 1)
                            .checked_sub(n)
                            .filter(|&id| id > 0)
                            .ok_or(BuildError::Syntax)?;
                        PendingTarget::Number(id)
                    } else if let Some(rel) = target.strip_prefix('+') {
                        let n = rel.parse::<usize>().map_err(|_| BuildError::Syntax)?;
                        if n == 0 {
                            return Err(BuildError::Syntax);
                        }
                        let id = group_count.checked_add(n).ok_or(BuildError::Syntax)?;
                        PendingTarget::Number(id)
                    } else if let Ok(n) = target.parse::<usize>() {
                        PendingTarget::Number(n)
                    } else {
                        PendingTarget::Name(target.to_owned())
                    };
                    out.push_str("(?:(?=)(*FAIL))");
                    raw_tokens.push(RawToken::Call(resolved));
                    i += len;
                    continue;
                }
                if let Some((next, scoped, updated)) = parse_flags(pattern, i, flags) {
                    if scoped {
                        scopes.push(LowerScope {
                            flags,
                            kind: ScopeKind::Normal,
                        });
                    }
                    flags = updated;
                    out.push_str(&pattern[i..next]);
                    i = next;
                    continue;
                }
                scopes.push(LowerScope {
                    flags,
                    kind: ScopeKind::Normal,
                });
                if rest.starts_with("(?<=")
                    || rest.starts_with("(?<!")
                    || rest.starts_with("(?=")
                    || rest.starts_with("(?!")
                    || rest.starts_with("(?>")
                    || rest.starts_with("(?:")
                    || rest.starts_with("(?(")
                    || rest.starts_with("(*")
                {
                    out.push('(');
                    i += 1;
                } else if rest.starts_with("(?<")
                    || rest.starts_with("(?P<")
                    || rest.starts_with("(?'")
                {
                    let start = i + if rest.starts_with("(?P<") { 4 } else { 3 };
                    let close = if rest.starts_with("(?'") { b'\'' } else { b'>' };
                    let end = parse_name(pattern, start, close).ok_or(BuildError::Syntax)?;
                    let name = &pattern[start..end];
                    group_count += 1;
                    names.entry(name.to_owned()).or_insert(group_count);
                    // Normalize (?'name'...) to (?<name>...) for the parser.
                    out.push_str("(?<");
                    out.push_str(name);
                    out.push('>');
                    i = end + 1;
                } else if rest.starts_with("(?") {
                    out.push('(');
                    i += 1;
                } else {
                    group_count += 1;
                    out.push('(');
                    i += 1;
                }
            }
            b')' => {
                if let Some(scope) = scopes.pop() {
                    flags = scope.flags;
                    match scope.kind {
                        ScopeKind::Normal => out.push(')'),
                        ScopeKind::ScriptRun { slot, .. } => {
                            out.push_str(")(*FAIL))");
                            raw_tokens.push(RawToken::ScriptCheck(slot));
                        }
                        ScopeKind::Define => {
                            out.push_str(")(*FAIL))");
                            raw_tokens.push(RawToken::DefineClose);
                        }
                    }
                } else {
                    out.push(')');
                }
                i += 1;
            }
            _ => {
                let next = scalar_end(pattern, i);
                out.push_str(&pattern[i..next]);
                i = next;
            }
        }
    }

    let mut tokens = Vec::with_capacity(raw_tokens.len());
    for raw in raw_tokens {
        tokens.push(match raw {
            RawToken::Verb(kind, name) => Token::Verb(kind, name),
            RawToken::Call(target) => {
                Token::Call(resolve_target(target, group_count, &names, true)?)
            }
            RawToken::Backref(target, mode) => {
                Token::Backref(resolve_target(target, group_count, &names, false)?, mode)
            }
            RawToken::ScriptMark(slot) => Token::ScriptMark(slot),
            RawToken::ScriptCheck(slot) => Token::ScriptCheck(slot),
            RawToken::DefineOpen => Token::DefineOpen,
            RawToken::DefineClose => Token::DefineClose,
        });
    }
    Ok((out, tokens, script_slots, has_code_units))
}

#[derive(Default)]
pub(crate) struct Program {
    pub(in super::super) code_units: bool,
    code: Vec<Op>,
    _code_charge: Option<WorkspaceCharge>,
    pub(crate) names: Vec<Option<String>>,
    group_starts: Vec<usize>,
    repeats: usize,
    script_runs: usize,
    repeat_depth: usize,
    limits: [Option<u32>; 3],
    first: Option<usize>,
    last: Option<char>,
    minimum: usize,
    atoms: usize,
    has_calls_or_define: bool,
    not_empty: bool,
    not_empty_atstart: bool,
}

struct CallNode {
    group: usize,
    start_pos: usize,
    return_pc: usize,
    saved_captures: Vec<Span>,
    saved_counters: Vec<Span>,
    saved_scripts: Vec<usize>,
    saved_region: Option<usize>,
    parent: Option<Rc<CallNode>>,
}

#[derive(Clone)]
struct State {
    pc: usize,
    pos: usize,
    top_start: usize,
    captures: Vec<Span>,
    counters: Vec<Span>,
    scripts: Vec<usize>,
    depth: usize,
    call_depth: usize,
    region: Option<usize>,
    calls: Option<Rc<CallNode>>,
}

impl State {
    fn has_active_call(&self, group: usize, pos: usize) -> bool {
        let mut cursor = self.calls.as_deref();
        while let Some(node) = cursor {
            if node.group == group && node.start_pos == pos {
                return true;
            }
            cursor = node.parent.as_deref();
        }
        false
    }

    fn return_from_call(&mut self, node: Rc<CallNode>) {
        self.captures = node.saved_captures.clone();
        self.counters = node.saved_counters.clone();
        self.scripts = node.saved_scripts.clone();
        self.region = node.saved_region;
        self.pc = node.return_pc;
        self.call_depth -= 1;
        self.calls = node.parent.clone();
    }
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
        let (lowered, tokens, script_slots, has_code_units) =
            lower_for_vm(pattern, caseless, mode)?;
        let (mut source, _source_charge) = super::prepare(heap, &lowered, caseless, mode)?;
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
        program.code_units = has_code_units;
        program.script_runs = script_slots;
        let mut verbs = tokens.into_iter();
        let mut define_stack = Vec::new();
        program.names.push(None);
        program.group_starts.push(0);
        program.emit(heap, &tree.expr, &mut verbs, &mut define_stack, 0, 0)?;
        if verbs.next().is_some() || !define_stack.is_empty() || program.code.len() > 8192 {
            return Err(BuildError::Syntax);
        }
        for (name, groups) in tree.named_groups {
            for group in groups {
                *program.names.get_mut(group).ok_or(BuildError::Syntax)? = Some(name.clone());
            }
        }
        if !startup.no_start_opt && !program.has_calls_or_define {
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
                        Op::Split(..) | Op::IfMissing(..) | Op::Call(_) | Op::Jump(_) => break,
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
                | Op::ScriptMark(_)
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
        verbs: &mut std::vec::IntoIter<Token>,
        define_stack: &mut Vec<usize>,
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
                    self.emit(heap, e, verbs, define_stack, next, scope)?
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
                    self.emit(heap, e, verbs, define_stack, next, id)?;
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
                let start_pc = self.code.len();
                self.group_starts.push(start_pc);
                self.code.push(Op::Open(n));
                self.emit(heap, e, verbs, define_stack, next, scope)?;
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
                self.emit(heap, child, verbs, define_stack, next, scope)?;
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
                self.emit(heap, e, verbs, define_stack, next, scope)?;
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
                        self.emit(heap, condition, verbs, define_stack, next, 0)?;
                        self.code.push(Op::Seal);
                        None
                    }
                    _ => return Err(BuildError::Syntax),
                };
                self.emit(heap, true_branch, verbs, define_stack, next, scope)?;
                let jump = self.code.len();
                self.code.push(Op::Jump(0));
                self.code[test] = match group {
                    Some(group) => Op::IfMissing(group, self.code.len()),
                    None => Op::Split(self.code.len(), 0),
                };
                self.emit(heap, false_branch, verbs, define_stack, next, scope)?;
                self.code[jump] = Op::Jump(self.code.len());
            }
            Expr::BacktrackingControlVerb(_) => {
                let token = verbs.next().ok_or(BuildError::Syntax)?;
                match token {
                    Token::Verb(kind, name) => self.code.push(Op::Verb(kind, name, scope)),
                    Token::Call(group) => {
                        self.has_calls_or_define = true;
                        self.code.push(Op::Call(group));
                    }
                    Token::Backref(group, mode) => self.code.push(Op::Backref(group, mode)),
                    Token::ScriptMark(slot) => self.code.push(Op::ScriptMark(slot)),
                    Token::ScriptCheck(slot) => self.code.push(Op::ScriptCheck(slot)),
                    Token::DefineOpen => {
                        self.has_calls_or_define = true;
                        define_stack.push(self.code.len());
                        self.code.push(Op::Jump(0));
                    }
                    Token::DefineClose => {
                        let open = define_stack.pop().ok_or(BuildError::Syntax)?;
                        self.code[open] = Op::Jump(self.code.len());
                    }
                }
            }
            Expr::KeepOut => self.code.push(Op::Keep),
            Expr::ContinueFromPreviousMatchEnd => self.code.push(Op::Anchor),
            Expr::Backref { group, casei } => {
                let mode = if *casei {
                    BackrefMode::Caseless
                } else {
                    BackrefMode::Exact
                };
                self.code.push(Op::Backref(*group, mode));
            }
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
                if self.atoms > 128 {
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
        let mut _call_charge = None;
        let mut call_capacity = 0usize;
        let mut stack = Vec::new();
        let state_bytes = (self.names.len() + self.repeats) * size_of::<Span>()
            + self.script_runs * size_of::<usize>();
        let state_charge = heap.reserve_workspace(state_bytes)?;
        let frame_bytes = size_of::<Frame>() + state_bytes;
        let call_node_bytes = size_of::<CallNode>() + state_bytes + 2 * size_of::<usize>();
        // Bound both peak space (including Vec growth) and cumulative work
        // for copies of large states, independent of the requested limits.
        let max_frames = (WORKSPACE / 2 / frame_bytes).max(1);
        let max_call_nodes = (WORKSPACE / 4 / call_node_bytes).max(1);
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
                top_start: at,
                captures: vec![(UNSET, UNSET); self.names.len()],
                counters: vec![(0, UNSET); self.repeats],
                scripts: vec![UNSET; self.script_runs],
                depth: 0,
                call_depth: 0,
                region: None,
                calls: None,
            };
            s.captures[0].0 = at;
            let mut calls = 0;
            let mut call_nodes = 0usize;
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
                    None => {
                        if let Some(node) = s.calls.as_ref()
                            && node.group == 0
                        {
                            let node = s.calls.take().unwrap();
                            s.return_from_call(node);
                        } else {
                            accept = true;
                        }
                    }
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
                        Op::Close(g) => {
                            s.captures[*g].1 = s.pos;
                            if let Some(node) = s.calls.as_ref()
                                && node.group == *g
                            {
                                let node = s.calls.take().unwrap();
                                s.return_from_call(node);
                            }
                        }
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
                        Op::Backref(g, mode) => {
                            if let Some(&(a, b)) = s.captures.get(*g)
                                && b != UNSET
                                && a <= b
                            {
                                steps = steps.checked_sub((b - a) / 64).ok_or(MATCH)?;
                                match mode {
                                    BackrefMode::Exact => {
                                        if text.as_bytes()[s.pos..]
                                            .starts_with(&text.as_bytes()[a..b])
                                        {
                                            s.pos += b - a;
                                        } else {
                                            fail = true;
                                        }
                                    }
                                    BackrefMode::Caseless | BackrefMode::Restricted => {
                                        let is_restricted = *mode == BackrefMode::Restricted;
                                        if let (Some(needle), Some(hay)) =
                                            (text.get(a..b), text.get(s.pos..))
                                        {
                                            let mut hay_chars = hay.chars();
                                            let mut matched = true;
                                            let mut consumed = 0usize;
                                            for nc in needle.chars() {
                                                match hay_chars.next() {
                                                    Some(hc)
                                                        if restricted::caseless_eq(
                                                            nc,
                                                            hc,
                                                            is_restricted,
                                                        ) =>
                                                    {
                                                        consumed += hc.len_utf8();
                                                    }
                                                    _ => {
                                                        matched = false;
                                                        break;
                                                    }
                                                }
                                            }
                                            if matched {
                                                s.pos += consumed;
                                            } else {
                                                fail = true;
                                            }
                                        } else {
                                            fail = true;
                                        }
                                    }
                                }
                            } else {
                                fail = true;
                            }
                        }
                        Op::Call(g) => {
                            let group = *g;
                            let already_active_here = if group == 0 {
                                s.top_start == s.pos || s.has_active_call(0, s.pos)
                            } else {
                                (s.captures[group].0 == s.pos && s.captures[group].1 == UNSET)
                                    || s.has_active_call(group, s.pos)
                            };
                            if already_active_here {
                                return Err(RECURSE_LOOP.into());
                            }
                            self.charge(&mut s, &mut calls)?;
                            if s.call_depth >= MAX_CALL_DEPTH {
                                return Err(DEPTH.into());
                            }
                            call_nodes += 1;
                            if call_nodes > max_call_nodes {
                                return Err(HEAP.into());
                            }
                            if call_nodes > call_capacity {
                                let next_cap = (call_capacity * 2).max(4).min(max_call_nodes);
                                let charge = heap.reserve_workspace(next_cap * call_node_bytes)?;
                                _call_charge = Some(charge);
                                call_capacity = next_cap;
                            }
                            steps = steps.checked_sub(copy_cost).ok_or(MATCH)?;
                            let node = Rc::new(CallNode {
                                group,
                                start_pos: s.pos,
                                return_pc: s.pc,
                                saved_captures: s.captures.clone(),
                                saved_counters: s.counters.clone(),
                                saved_scripts: s.scripts.clone(),
                                saved_region: s.region,
                                parent: s.calls.take(),
                            });
                            s.calls = Some(node);
                            s.call_depth += 1;
                            s.region = None;
                            s.pc = self.group_starts[group];
                        }
                        Op::ScriptMark(slot) => {
                            s.scripts[*slot] = s.pos;
                        }
                        Op::ScriptCheck(slot) => {
                            let begin = s.scripts[*slot];
                            if begin == UNSET || begin > s.pos {
                                fail = true;
                            } else if let Some(span) = text.get(begin..s.pos) {
                                steps = steps.checked_sub(span.len() / 64).ok_or(MATCH)?;
                                if !script_run::is_valid_script_run(span) {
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
                                // ACCEPT commits the innermost assertion, the
                                // active subroutine, or the whole match.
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
                                } else if let Some(node) = s.calls.take() {
                                    s.return_from_call(node);
                                } else {
                                    accept = true;
                                }
                            }
                            Verb::Mark => stack.push(Frame::Mark(pc, s.pos)),
                            Verb::Skip => {
                                let target = if name.is_some() {
                                    steps = steps.checked_sub(stack.len()).ok_or(MATCH)?;
                                    stack.iter().rev().find_map(|f| match f {
                                        Frame::Mark(i, pos)
                                            if matches!(
                                                &self.code[*i],
                                                Op::Verb(_, label, _) if label == name
                                            ) =>
                                        {
                                            Some(*pos)
                                        }
                                        _ => None,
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
    matches!(
        parts.as_slice(),
        [
            Expr::Repeat {
                child,
                lo: 0,
                hi: 1,
                ..
            },
            Expr::Assertion(Assertion::EndText)
        ] if matches!(child.as_ref(), Expr::Literal { val, .. } if val == "\n")
    )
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

    #[test]
    fn recursive_subroutines_backtrack_restore_captures_and_detect_left_recursion() {
        assert_eq!(
            run(r"\((?:[^()]|(?R))*\)", "x((a)(b(c)))y"),
            Ok(Some(vec![(1, 12)]))
        );
        assert_eq!(
            run(r"^(a(?1)?b)$", "aaabbb"),
            Ok(Some(vec![(0, 6), (0, 6)]))
        );
        assert_eq!(run(r"^(a(?1)?b)$", "aab"), Ok(None));
        assert_eq!(
            run(r"^(?(DEFINE)(?<A>aa|a))(?&A)a$", "aa"),
            Ok(Some(vec![(0, 2), (UNSET, UNSET)]))
        );
        assert_eq!(run(r"(?R)", "a"), Err(RECURSE_LOOP));
        assert_eq!(run(r"(?<A>(?&A)a)", "a"), Err(RECURSE_LOOP));
        assert_eq!(run(r"(?<A>(?&B))(?<B>(?&A))", "a"), Err(RECURSE_LOOP));
    }

    #[test]
    fn variable_length_script_runs_and_restricted_backrefs_match_pcre2() {
        assert_eq!(
            run(r"^(*sr:.*)(.*)$", "ab\u{0430}"),
            Ok(Some(vec![(0, 4), (2, 4)]))
        );
        assert_eq!(run(r"^(*asr:.*)(.*)$", "ab\u{0430}"), Ok(None));
        assert_eq!(run(r"^(*sr:a+)a$", "aa"), Ok(Some(vec![(0, 2)])));
        assert_eq!(run(r"^(*asr:a+)a$", "aa"), Ok(None));
        assert_eq!(run(r"(?ir)(.)\1", "kK"), Ok(Some(vec![(0, 2), (0, 1)])));
        assert_eq!(run(r"(?ir)(.)\1", "k\u{212a}"), Ok(None));
        assert_eq!(
            run(r"(?ir)(.)\1", "\u{00e9}\u{00c9}"),
            Ok(Some(vec![(0, 4), (0, 2)]))
        );
    }
}
