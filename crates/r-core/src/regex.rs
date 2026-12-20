//! Pure-Rust regex engine for the conformance surface — a backtracking
//! matcher for plain searches plus a tagged NFA for POSIX captures, over the
//! POSIX ERE subset R's grep family exercises: literals,
//! `.` `*` `+` `?` quantifiers, bracket classes with ranges and negation,
//! `^` `$` anchors, `|` alternation, and `()` grouping. Leftmost-match
//! semantics exactly as POSIX requires for grep/regexpr.

mod approx;
mod classes;
pub(crate) use classes::Classes;
mod owned;
pub use approx::{ApproxPattern, BackrefPattern};
pub use owned::SessionPattern;

/// One compiled pattern — the AST the matcher walks.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    Char(char),
    Backref(usize),
    Any,
    Class {
        negate: bool,
        classes: Classes,
        ranges: Vec<(char, char)>,
        chars: Vec<char>,
    },
    // The boolean selects greedy vs TRE's minimal (*? and +?) repetition.
    Star(Box<Node>, bool),
    Plus(Box<Node>, bool),
    Opt(Box<Node>, bool),
    Repeat(Box<Node>, usize, usize, bool),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    /// A capturing group. The index is the POSIX subexpression number,
    /// assigned in opening-parenthesis order; index zero is the whole match.
    Group(Box<Node>, usize),
    Anchor(Anchor),
}

/// Zero-width assertions may share an epsilon path in the tagged NFA.
/// Each variant contributes one independent requirement to that path.
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub(crate) enum Anchor {
    Start = 1,
    End = 2,
    WordStart = 4,
    WordEnd = 8,
    Boundary = 16,
    Interior = 32,
}

impl Anchor {
    pub(crate) fn accepts(mask: u8, previous: Option<char>, next: Option<char>) -> bool {
        let requires = |anchor: Self| mask & anchor as u8 != 0;
        if (requires(Self::Start) && previous.is_some()) || (requires(Self::End) && next.is_some())
        {
            return false;
        }
        if mask & !(Self::Start as u8 | Self::End as u8) == 0 {
            return true;
        }
        let word = |ch| ch == '_' || crate::support::identifier::identifier_alnum(ch);
        let left = previous.is_some_and(word);
        let right = next.is_some_and(word);
        // TRE treats both subject edges as boundaries even beside punctuation.
        let boundary = previous.is_none() || next.is_none() || left != right;
        (!requires(Self::WordStart) || (!left && right))
            && (!requires(Self::WordEnd) || (left && !right))
            && (!requires(Self::Boundary) || boundary)
            && (!requires(Self::Interior) || !boundary)
    }

    pub(crate) fn at(mask: u8, chars: &[char], pos: usize, offset: usize) -> bool {
        // Repeated TRE searches restart on a suffix with REG_NOTBOL.
        // Word assertions see the new edge, while ^ still tests absolute zero.
        if pos == offset && offset != 0 {
            return mask & Self::Start as u8 == 0
                && Self::accepts(mask, None, chars.get(pos).copied());
        }
        mask == 0
            || Self::accepts(
                mask,
                pos.checked_sub(1).and_then(|i| chars.get(i)).copied(),
                chars.get(pos).copied(),
            )
    }
}

#[derive(Clone, Copy, Default)]
struct Flags {
    ignore_case: bool,
    newline: bool,
    ungreedy: bool,
}

struct ParseState {
    next_group: usize,
    flags: Flags,
    single_byte: bool,
    wide_named_case: Option<bool>,
    backrefs: bool,
}

fn parse_pattern(pattern: &str) -> (Node, usize) {
    parse_pattern_with_case(pattern, false, false)
}

fn parse_pattern_with_case(pattern: &str, ignore_case: bool, single_byte: bool) -> (Node, usize) {
    parse_tree(pattern, ignore_case, single_byte, None, false)
}
fn parse_tree(
    pattern: &str,
    ignore_case: bool,
    single_byte: bool,
    wide_named_case: Option<bool>,
    backrefs: bool,
) -> (Node, usize) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut state = ParseState {
        next_group: 1,
        flags: Flags {
            ignore_case,
            ..Flags::default()
        },
        single_byte,
        wide_named_case,
        backrefs,
    };
    let node = parse_alternation(&chars, &mut 0, &mut state, 0);
    (node, state.next_group - 1)
}

#[cfg(test)]
pub(crate) fn parse_pattern_for_tnfa(pattern: &str) -> (Node, usize) {
    parse_pattern(pattern)
}

fn parse_alternation(chars: &[char], pos: &mut usize, state: &mut ParseState, depth: i32) -> Node {
    let mut branches = vec![parse_concat(chars, pos, state, depth)];
    while *pos < chars.len() && chars[*pos] == '|' {
        *pos += 1;
        branches.push(parse_concat(chars, pos, state, depth));
    }
    if branches.len() == 1
        && let Some(only) = branches.pop()
    {
        only
    } else {
        Node::Alt(branches)
    }
}

fn parse_concat(chars: &[char], pos: &mut usize, state: &mut ParseState, depth: i32) -> Node {
    let mut nodes = Vec::new();
    while *pos < chars.len() && chars[*pos] != '|' && chars[*pos] != ')' {
        nodes.push(parse_quantified(chars, pos, state, depth));
    }
    if nodes.len() == 1
        && let Some(only) = nodes.pop()
    {
        only
    } else {
        Node::Concat(nodes)
    }
}

fn parse_quantified(chars: &[char], pos: &mut usize, state: &mut ParseState, depth: i32) -> Node {
    // Configure leaves in their lexical scope. Applying case folding to the
    // completed tree would overwrite nested (?-i:...) exceptions.
    let group = chars.get(*pos) == Some(&'(');
    let mut atom = parse_atom(chars, pos, state, depth);
    if !group {
        atom.configure_classes(
            state.flags.ignore_case,
            state.single_byte,
            state.wide_named_case,
        );
    }
    if *pos >= chars.len() {
        return atom;
    }
    match chars[*pos] {
        '*' => {
            *pos += 1;
            let greedy = consume_question(chars, pos) == state.flags.ungreedy;
            Node::Star(Box::new(atom), greedy)
        }
        '+' => {
            *pos += 1;
            let greedy = consume_question(chars, pos) == state.flags.ungreedy;
            Node::Plus(Box::new(atom), greedy)
        }
        '?' => {
            *pos += 1;
            let greedy = consume_question(chars, pos) == state.flags.ungreedy;
            Node::Opt(Box::new(atom), greedy)
        }
        '{' => {
            let start = *pos;
            let mut end = start + 1;
            while chars.get(end).is_some_and(char::is_ascii_digit) {
                end += 1
            }
            let min = chars[start + 1..end]
                .iter()
                .collect::<String>()
                .parse::<usize>();
            let Ok(min) = min else { return atom };
            let max = if chars.get(end) == Some(&',') {
                end += 1;
                let n = end;
                while chars.get(end).is_some_and(char::is_ascii_digit) {
                    end += 1
                }
                if n == end {
                    usize::MAX
                } else if let Ok(max) = chars[n..end].iter().collect::<String>().parse() {
                    max
                } else {
                    return atom;
                }
            } else {
                min
            };
            if chars.get(end) != Some(&'}') || max < min {
                return atom;
            }
            *pos = end + 1;
            let greedy = consume_question(chars, pos) == state.flags.ungreedy;
            if min == 1 && max == 1 {
                atom
            } else {
                Node::Repeat(Box::new(atom), min, max, greedy)
            }
        }
        _ => atom,
    }
}

fn consume_question(chars: &[char], pos: &mut usize) -> bool {
    if *pos < chars.len() && chars[*pos] == '?' {
        *pos += 1;
        true
    } else {
        false
    }
}

fn parse_atom(chars: &[char], pos: &mut usize, state: &mut ParseState, depth: i32) -> Node {
    if *pos >= chars.len() {
        return Node::Concat(vec![]);
    }
    match chars[*pos] {
        '(' => {
            *pos += 1;
            // Direct callers may skip diagnostic validation. An empty
            // alternation cannot match and bounds recursion on this path.
            if depth >= MAX_GROUP_DEPTH {
                *pos = chars.len();
                return Node::Alt(Vec::new());
            }
            let outer = state.flags;
            let capture = chars.get(*pos) != Some(&'?');
            let group = state.next_group;
            if capture {
                state.next_group += 1;
            } else {
                *pos += 1;
                let mut enable = true;
                // Keep in step with TreSyntaxParser::parse_group. A bare
                // option affects the remainder of its enclosing group.
                while let Some(&ch) = chars.get(*pos) {
                    *pos += 1;
                    match ch {
                        '-' => enable = false,
                        'i' => state.flags.ignore_case = enable,
                        'U' => state.flags.ungreedy = enable,
                        'n' => state.flags.newline = enable,
                        'r' => {} // Association does not affect the whole-match span.
                        ':' => break,
                        '#' => {
                            while *pos < chars.len() && chars[*pos] != ')' {
                                *pos += 1;
                            }
                            *pos += usize::from(*pos < chars.len());
                            return Node::Concat(Vec::new());
                        }
                        ')' => return Node::Concat(Vec::new()),
                        _ => return Node::Alt(Vec::new()),
                    }
                }
            }
            let inner = parse_alternation(chars, pos, state, depth + 1);
            state.flags = outer;
            if *pos < chars.len() && chars[*pos] == ')' {
                *pos += 1;
            }
            if capture {
                Node::Group(Box::new(inner), group)
            } else {
                inner
            }
        }
        '[' => {
            *pos += 1;
            let mut negate = false;
            if *pos < chars.len() && chars[*pos] == '^' {
                negate = true;
                *pos += 1;
            }
            let mut ranges = Vec::new();
            let mut class_chars = Vec::new();
            let mut classes = Classes::default();
            // A leading ] is a literal exactly as POSIX.
            if *pos < chars.len() && chars[*pos] == ']' {
                class_chars.push(']');
                *pos += 1;
            }
            while *pos < chars.len() && chars[*pos] != ']' {
                let c = chars[*pos];
                if *pos + 2 < chars.len() && chars[*pos + 1] == '-' && chars[*pos + 2] != ']' {
                    ranges.push((c, chars[*pos + 2]));
                    *pos += 3;
                } else if let Some(len) = classes.consume(&chars[*pos..]) {
                    *pos += len;
                } else {
                    class_chars.push(c);
                    *pos += 1;
                }
            }
            if *pos < chars.len() {
                *pos += 1; // closing ]
            }
            Node::Class {
                negate,
                ranges,
                chars: class_chars,
                classes,
            }
        }
        '.' => {
            *pos += 1;
            if state.flags.newline {
                Node::Class {
                    negate: true,
                    ranges: vec![],
                    chars: vec!['\n'],
                    classes: Classes::default(),
                }
            } else {
                Node::Any
            }
        }
        '^' => {
            *pos += 1;
            Node::Anchor(Anchor::Start)
        }
        '$' => {
            *pos += 1;
            Node::Anchor(Anchor::End)
        }
        '\\' => {
            *pos += 1;
            if *pos < chars.len() {
                let c = chars[*pos];
                *pos += 1;
                // TRE's class escapes exactly as GNU compiles them — the
                // whitespace, digit and word classes R's patterns read.
                match c {
                    '1'..='9' if state.backrefs => Node::Backref(c as usize - '1' as usize),
                    '<' => Node::Anchor(Anchor::WordStart),
                    '>' => Node::Anchor(Anchor::WordEnd),
                    'b' => Node::Anchor(Anchor::Boundary),
                    'B' => Node::Anchor(Anchor::Interior),
                    's' | 'S' | 'd' | 'D' | 'w' | 'W' => Node::Class {
                        negate: c.is_ascii_uppercase(),
                        classes: Classes::single(match c {
                            's' | 'S' => "space",
                            'd' | 'D' => "digit",
                            _ => "alnum",
                        }),
                        ranges: vec![],
                        chars: if matches!(c, 'w' | 'W') {
                            vec!['_']
                        } else {
                            vec![]
                        },
                    },
                    't' => Node::Char('\t'),
                    'n' => Node::Char('\n'),
                    'r' => Node::Char('\r'),
                    'f' => Node::Char('\x0c'),
                    'a' => Node::Char('\x07'),
                    'e' => Node::Char('\x1b'),
                    _ => Node::Char(c),
                }
            } else {
                Node::Char('\\')
            }
        }
        c => {
            *pos += 1;
            Node::Char(c)
        }
    }
}

/// Legacy ASCII substitutions for the non-TRE fallback. The native
/// pattern parser recognizes classes only inside bracket expressions.
pub fn expand_posix_classes(pattern: &str) -> String {
    let expansions: &[(&str, &str)] = &[
        ("alnum", "A-Za-z0-9"),
        ("alpha", "A-Za-z"),
        ("blank", " \t"),
        ("cntrl", "\x00-\x1f\x7f"),
        ("digit", "0-9"),
        ("graph", "!-~"),
        ("lower", "a-z"),
        ("print", " -~"),
        ("punct", "!-/:-@[-`{-~"),
        ("space", " \t\n\x0b\x0c\r"),
        ("upper", "A-Z"),
        ("xdigit", "A-Fa-f0-9"),
    ];
    let mut out = pattern.to_string();
    for (name, expansion) in expansions {
        let token = format!("[:{}:]", name);
        while out.contains(&token) {
            out = out.replace(&token, expansion);
        }
    }
    out
}

pub fn regex_search(pattern: &str, text: &str) -> Option<(usize, usize)> {
    PosixPattern::new(pattern).find(&text.chars().collect::<Vec<_>>(), 0)
}

// Bound parser recursion independently of input length. The diagnostic and
// matching parsers both descend only at group boundaries.
const MAX_GROUP_DEPTH: i32 = 64;

// Adjacent literal atoms have no internal tag boundaries. Balancing only
// these runs keeps TRE's precedence between tagged children intact.
pub(crate) fn atom_runs(nodes: &[Node]) -> impl Iterator<Item = &[Node]> {
    fn atom(node: &Node) -> bool {
        matches!(node, Node::Char(_) | Node::Any | Node::Class { .. })
    }
    nodes.chunk_by(|left, right| atom(left) && atom(right))
}

fn needs_repetition_tags(node: &Node, grouped: bool) -> bool {
    match node {
        Node::Anchor(Anchor::WordStart | Anchor::WordEnd | Anchor::Boundary | Anchor::Interior) => {
            true
        }
        Node::Group(inner, _) => needs_repetition_tags(inner, true),
        // Simple backtracking subtracts a scalar per repetition. A
        // noncapturing group can put a whole expression here instead.
        Node::Opt(inner, true)
        | Node::Repeat(inner, _, _, true)
        | Node::Star(inner, true)
        | Node::Plus(inner, true) => {
            grouped || !matches!(**inner, Node::Char(_) | Node::Any | Node::Class { .. })
        }
        Node::Star(_, false)
        | Node::Plus(_, false)
        | Node::Opt(_, false)
        | Node::Repeat(_, _, _, false) => true,
        Node::Alt(parts) => {
            grouped
                || parts
                    .iter()
                    .any(|part| needs_repetition_tags(part, grouped))
        }
        Node::Concat(parts) => {
            // Keep a single ungrouped greedy repetition on the simple
            // path. Backtracking across several grows exponentially.
            let mut repeated = false;
            parts.iter().any(|part| {
                // A scoped expression can need a shorter alternative
                // to let the rest of the concatenation match.
                if matches!(part, Node::Concat(_) | Node::Alt(_)) {
                    return true;
                }
                if matches!(
                    part,
                    Node::Star(..) | Node::Plus(..) | Node::Opt(..) | Node::Repeat(..)
                ) {
                    if repeated {
                        return true;
                    }
                    repeated = true;
                }
                needs_repetition_tags(part, grouped)
            })
        }
        _ => false,
    }
}

/// A compiled extended regular expression reused for successive matches.
pub struct PosixPattern {
    node: Node,
    group_count: usize,
    tagged_search: bool,
    tnfa: std::sync::OnceLock<Option<crate::regex_tnfa::TaggedNfa>>,
}

impl PosixPattern {
    pub fn new(pattern: &str) -> Self {
        let (node, group_count) = parse_pattern(pattern);
        let tagged_search = needs_repetition_tags(&node, false);
        Self {
            node,
            group_count,
            tagged_search,
            tnfa: std::sync::OnceLock::new(),
        }
    }

    fn tagged_nfa(&self) -> Result<&crate::regex_tnfa::TaggedNfa, CaptureSearchOverflow> {
        self.tnfa
            .get_or_init(|| {
                crate::regex_tnfa::fits_workspace(&self.node)
                    .then(|| {
                        crate::regex_tnfa::TaggedNfa::compile_reserved(
                            &self.node,
                            self.group_count,
                            |_| Ok(()),
                        )
                        .ok()
                        .map(|(nfa, _)| nfa)
                    })
                    .flatten()
            })
            .as_ref()
            .ok_or(CaptureSearchOverflow)
    }

    pub fn find(&self, chars: &[char], offset: usize) -> Option<(usize, usize)> {
        if self.tagged_search {
            return self.tagged_nfa().ok()?.find(chars, offset)?.captures[0];
        }
        (offset..=chars.len())
            .find_map(|start| match_at(&self.node, chars, start).map(|end| (start, end)))
    }

    pub fn group_count(&self) -> usize {
        self.group_count
    }
}

/// Greedy recursive matcher with backtracking — returns the end position
/// of the longest match starting exactly at `start`.
fn match_at(node: &Node, chars: &[char], start: usize) -> Option<usize> {
    match node {
        Node::Concat(nodes) => match_concat(nodes, chars, start),
        _ => match_concat(std::slice::from_ref(node), chars, start),
    }
}

fn match_concat(mut nodes: &[Node], chars: &[char], mut pos: usize) -> Option<usize> {
    while let Some((node, rest)) = nodes.split_first() {
        if matches!(
            node,
            Node::Star(..) | Node::Plus(..) | Node::Repeat(..) | Node::Opt(..)
        ) {
            break;
        }
        pos = match_single_node(node, chars, pos)?;
        nodes = rest;
    }
    if nodes.is_empty() {
        return Some(pos);
    }
    match &nodes[0] {
        Node::Star(inner, _) | Node::Plus(inner, _) | Node::Repeat(inner, ..) => {
            let (min, max) = match &nodes[0] {
                Node::Plus(_, _) => (1, usize::MAX),
                Node::Repeat(_, min, max, _) => (*min, *max),
                _ => (0, usize::MAX),
            };
            // Repeated groups and compound expressions use the tagged
            // engine. Each consuming simple atom advances one scalar,
            // so backtrack over the offsets directly, without a subject-
            // sized vector. Zero-width matches terminate below.
            let mut current = pos;
            let mut count = 0;
            while count < max {
                let Some(next) = match_single(inner, chars, current) else {
                    break;
                };
                count += 1;
                if next == current {
                    // Further empty repetitions have the same end offset.
                    if count <= min {
                        return match_concat(&nodes[1..], chars, current);
                    }
                    break;
                }
                debug_assert_eq!(next, current + 1);
                current = next;
            }
            (pos.checked_add(min)?..=current)
                .rev()
                .find_map(|end| match_concat(&nodes[1..], chars, end))
        }
        Node::Opt(inner, _) => {
            if let Some(next) = match_single(inner, chars, pos)
                && let Some(end) = match_concat(&nodes[1..], chars, next)
            {
                return Some(end);
            }
            match_concat(&nodes[1..], chars, pos)
        }
        _ => unreachable!("ordinary atoms already consumed"),
    }
}

fn match_single(node: &Node, chars: &[char], pos: usize) -> Option<usize> {
    match node {
        Node::Group(inner, _) => match_at(inner, chars, pos),
        Node::Alt(branches) => {
            // POSIX leftmost-longest across branches.
            let mut best: Option<usize> = None;
            for branch in branches {
                if let Some(end) = match_at(branch, chars, pos) {
                    best = Some(best.map_or(end, |b: usize| b.max(end)));
                }
            }
            best
        }
        other => match_single_node(other, chars, pos),
    }
}

fn match_single_node(node: &Node, chars: &[char], pos: usize) -> Option<usize> {
    match node {
        Node::Char(c) => {
            if pos < chars.len() && chars[pos] == *c {
                Some(pos + 1)
            } else {
                None
            }
        }
        Node::Any => {
            if pos < chars.len() {
                Some(pos + 1)
            } else {
                None
            }
        }
        Node::Class {
            negate,
            ranges,
            chars: class_chars,
            classes,
        } => {
            if pos >= chars.len() {
                return None;
            }
            let c = chars[pos];
            let inside = classes.matches(c, ranges, class_chars);
            if inside != *negate {
                Some(pos + 1)
            } else {
                None
            }
        }
        Node::Backref(_) => None, // Only the capture-aware graph parses these.
        Node::Anchor(anchor) => Anchor::at(*anchor as u8, chars, pos, 0).then_some(pos),
        Node::Group(inner, _) => match_at(inner, chars, pos),
        Node::Alt(branches) => {
            let mut best: Option<usize> = None;
            for branch in branches {
                if let Some(end) = match_at(branch, chars, pos) {
                    best = Some(best.map_or(end, |b: usize| b.max(end)));
                }
            }
            best
        }
        Node::Concat(nodes) => match_concat(nodes, chars, pos),
        Node::Repeat(..) => match_concat(std::slice::from_ref(node), chars, pos),
        Node::Star(inner, _) => {
            let mut current = pos;
            loop {
                match match_single(inner, chars, current) {
                    Some(next) if next > current => current = next,
                    _ => break,
                }
            }
            Some(current)
        }
        Node::Plus(inner, _) => {
            let first = match_single(inner, chars, pos)?;
            let mut current = first;
            loop {
                match match_single(inner, chars, current) {
                    Some(next) if next > current => current = next,
                    _ => break,
                }
            }
            Some(current)
        }
        Node::Opt(inner, _) => match match_single(inner, chars, pos) {
            Some(next) => Some(next),
            None => Some(pos),
        },
    }
}

/// Capture spans in character coordinates. Index zero is the whole match;
/// indices one and higher are POSIX parenthesized subexpressions.
pub type CaptureSpans = Vec<Option<(usize, usize)>>;

/// A leftmost-longest match with POSIX capture positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PosixCaptureMatch {
    pub start: usize,
    pub end: usize,
    pub captures: CaptureSpans,
}

/// The tagged automaton would exceed the compilation workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSearchOverflow;

impl PosixPattern {
    /// Leftmost-longest search with POSIX capture positions. Character
    /// positions are used throughout; callers perform any byte conversion
    /// their interface requires.
    pub fn find_captures(
        &self,
        chars: &[char],
        offset: usize,
    ) -> Result<Option<PosixCaptureMatch>, CaptureSearchOverflow> {
        Ok(self.tagged_nfa()?.find(chars, offset))
    }
}

/// Whether the pure-Rust capture matcher implements every construct in this
/// pattern. TRE extensions whose semantics differ materially (backreferences,
/// minimal repetitions, approximate repetitions, `(?...)` forms and numeric
/// escapes) deliberately fall back to the previous engine.
pub fn capture_engine_supports(pattern: &str) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0usize;
    let mut in_class = false;
    let mut class_first = false;
    while i < chars.len() {
        let c = chars[i];
        if in_class {
            if c == ']' && !class_first {
                in_class = false;
            } else if class_first {
                class_first = false;
            }
            i += 1;
            continue;
        }
        match c {
            '[' => {
                in_class = true;
                class_first = true;
                i += 1;
            }
            '\\' => {
                let Some(escaped) = chars.get(i + 1).copied() else {
                    return true; // validation reports the trailing escape first
                };
                if escaped.is_ascii_digit() || matches!(escaped, 'x' | 'Q') {
                    return false;
                }
                i += 2;
            }
            '(' => {
                if chars.get(i + 1) == Some(&'?') {
                    return false;
                }
                i += 1;
            }
            '*' | '+' | '?' => {
                if chars.get(i + 1) == Some(&'?') {
                    return false;
                }
                i += 1;
            }
            '{' => {
                let mut end = i + 1;
                while chars.get(end).is_some_and(char::is_ascii_digit) {
                    end += 1;
                }
                if end == i + 1 {
                    return false;
                }
                if chars.get(end) == Some(&',') {
                    end += 1;
                    while chars.get(end).is_some_and(char::is_ascii_digit) {
                        end += 1;
                    }
                }
                if chars.get(end) != Some(&'}') {
                    return false;
                }
                if chars.get(end + 1) == Some(&'?') {
                    return false;
                }
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    true
}

/// TRE's POSIX compile-time diagnostic codes. The discriminants mirror
/// `tre.h`; `reason` is the exact `tre_regerror` text R exposes through
/// `reg_report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosixRegexError {
    BadPat,
    Collate,
    CType,
    Escape,
    Subreg,
    Brack,
    Paren,
    Brace,
    BadBr,
    Range,
    Space,
    BadRpt,
}

impl PosixRegexError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::BadPat => "Invalid regexp",
            Self::Collate => "Unknown collating element",
            Self::CType => "Unknown character class name",
            Self::Escape => "Trailing backslash",
            Self::Subreg => "Invalid back reference",
            Self::Brack => "Missing ']'",
            Self::Paren => "Missing ')'",
            Self::Brace => "Missing '}'",
            Self::BadBr => "Invalid contents of {}",
            Self::Range => "Invalid character range",
            Self::Space => "Out of memory",
            Self::BadRpt => "Invalid use of repetition operators",
        }
    }
}

/// Validate the syntax of a POSIX ERE exactly as R's bundled TRE parser
/// does. This is a diagnostic parser only: it follows tre-parse.c's
/// acceptance rules (including its empty-atom treatment of leading
/// repetition operators, TRE's `(?...)` extensions, and its approximate-
/// repetition grammar) without building the matching automaton.
pub fn validate_posix_ere(pattern: &str) -> Result<(), PosixRegexError> {
    validate_posix_for_positions(pattern).map(|_| ())
}

/// Report real references while validating, excluding escaped backslashes,
/// comments and bracket expressions.
pub fn validate_posix_for_positions(pattern: &str) -> Result<bool, PosixRegexError> {
    let backrefs = validate_bounded(pattern, MAX_GROUP_DEPTH)?;
    if pattern.contains(['(', '*', '+', '?', '{']) {
        let (node, _) = parse_pattern(pattern);
        if needs_repetition_tags(&node, false) && !crate::regex_tnfa::fits_workspace(&node) {
            return Err(PosixRegexError::Space);
        }
    }
    Ok(backrefs)
}

fn validate_bounded(pattern: &str, max_depth: i32) -> Result<bool, PosixRegexError> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut parser = TreSyntaxParser {
        chars: &chars,
        pos: 0,
        depth: 0,
        max_depth,
        submatches: 0,
        max_backref: -1,
    };
    parser.parse_re()?;
    if parser.depth > 0 {
        return Err(PosixRegexError::Paren);
    }
    if parser.max_backref > parser.submatches {
        return Err(PosixRegexError::Subreg);
    }
    Ok(parser.max_backref > 0)
}

struct TreSyntaxParser<'a> {
    chars: &'a [char],
    pos: usize,
    depth: i32,
    max_depth: i32,
    submatches: i32,
    max_backref: i32,
}

impl TreSyntaxParser<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    /// Parse branches until the end of the pattern or the closing `)` of
    /// the innermost open group. TRE deliberately treats a top-level `)`
    /// as a literal; only a positive parenthesis depth terminates a RE.
    fn parse_re(&mut self) -> Result<(), PosixRegexError> {
        while let Some(ch) = self.peek(0) {
            match ch {
                '|' => self.pos += 1,
                ')' if self.depth > 0 => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(());
                }
                _ => self.parse_piece()?,
            }
        }
        Ok(())
    }

    fn parse_piece(&mut self) -> Result<(), PosixRegexError> {
        self.parse_atom()?;
        // A chain of postfix operators can build a deeply nested expression
        // without any parentheses, including in a capture-aware backend.
        let mut quantifiers = 0usize;
        loop {
            match self.peek(0) {
                Some('*' | '+' | '?') => {
                    // A question mark directly after one of these operators
                    // is TRE's minimal-repetition marker. Star/plus in the
                    // same position is reserved and is REG_BADRPT.
                    if self.peek(1) == Some('?') {
                        self.pos += 2;
                    } else if matches!(self.peek(1), Some('*' | '+')) {
                        return Err(PosixRegexError::BadRpt);
                    } else {
                        self.pos += 1;
                    }
                }
                Some('{') => {
                    self.pos += 1;
                    self.parse_bound()?;
                }
                _ => return Ok(()),
            }
            quantifiers += 1;
            if quantifiers > self.max_depth as usize {
                return Err(PosixRegexError::Space);
            }
        }
    }

    fn parse_atom(&mut self) -> Result<(), PosixRegexError> {
        let Some(c) = self.peek(0) else {
            return Ok(());
        };
        match c {
            '(' => self.parse_group(),
            '[' => {
                self.pos += 1;
                self.parse_bracket()
            }
            '\\' => self.parse_escape(),
            '.' | '^' | '$' => {
                self.pos += 1;
                Ok(())
            }
            // tre-parse.c creates an empty atom when one of these is seen
            // where an atom is expected; the postfix parser then consumes it.
            '*' | '+' | '?' | '{' | '|' => Ok(()),
            ')' if self.depth > 0 => Ok(()),
            _ => {
                self.pos += 1;
                Ok(())
            }
        }
    }

    fn parse_group(&mut self) -> Result<(), PosixRegexError> {
        if self.depth >= self.max_depth {
            return Err(PosixRegexError::Space);
        }
        debug_assert_eq!(self.peek(0), Some('('));
        if self.peek(1) != Some('?') {
            self.pos += 1;
            self.depth += 1;
            self.submatches += 1;
            return self.parse_re();
        }

        // TRE's Perl-like `(?...)` extension syntax: only i/n/r/U flags,
        // `-`, a scoped `:` group, comments, and immediate `)` are accepted.
        self.pos += 2;
        loop {
            let Some(c) = self.peek(0) else {
                return Err(PosixRegexError::BadPat);
            };
            match c {
                'i' | 'n' | 'r' | 'U' | '-' => self.pos += 1,
                ':' => {
                    self.pos += 1;
                    self.depth += 1;
                    return self.parse_re();
                }
                '#' => {
                    self.pos += 1;
                    while let Some(c) = self.peek(0) {
                        if c == ')' {
                            self.pos += 1;
                            return Ok(());
                        }
                        self.pos += 1;
                    }
                    return Err(PosixRegexError::BadPat);
                }
                ')' => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(PosixRegexError::BadPat),
            }
        }
    }

    fn parse_bracket(&mut self) -> Result<(), PosixRegexError> {
        if self.peek(0) == Some('^') {
            self.pos += 1;
        }
        let first = self.pos;
        loop {
            let Some(c) = self.peek(0) else {
                return Err(PosixRegexError::Brack);
            };
            if c == ']' && self.pos > first {
                self.pos += 1;
                return Ok(());
            }

            // Ranges are recognized before character-class operators, and
            // two ranges cannot share an endpoint exactly as tre-parse.c.
            if self.pos + 2 < self.chars.len()
                && self.peek(1) == Some('-')
                && let Some(max) = self.peek(2)
                && max != ']'
            {
                let min = c;
                self.pos += 3;
                if min > max {
                    return Err(PosixRegexError::Range);
                }
                continue;
            }
            if self.pos + 1 < self.chars.len()
                && c == '['
                && matches!(self.peek(1), Some('.' | '='))
            {
                return Err(PosixRegexError::Collate);
            }
            if self.pos + 1 < self.chars.len() && c == '[' && self.peek(1) == Some(':') {
                let mut end = self.pos + 2;
                while end < self.chars.len() && self.chars[end] != ':' {
                    end += 1;
                }
                if end == self.chars.len() {
                    return Err(PosixRegexError::CType);
                }
                let name: String = self.chars[self.pos + 2..end].iter().collect();
                if crate::support::wctype::predicate(&name).is_none() {
                    return Err(PosixRegexError::CType);
                }
                if end + 2 > self.chars.len() {
                    // The pinned GNU build's UB path reads beyond the end for
                    // a valid named class whose closing colon is the final
                    // byte; tre_new_item's growth guard deterministically
                    // surfaces as REG_ESPACE there. That is the observable
                    // oracle contract even though the source mechanism is UB.
                    return Err(PosixRegexError::Space);
                }
                // TRE advances endptr + 2 unconditionally. It does not check
                // that the byte after the colon really is `]`; one byte there
                // is consumed either way.
                self.pos = end + 2;
                continue;
            }
            if c == '-' && self.pos != first && self.peek(1) != Some(']') {
                return Err(PosixRegexError::Range);
            }
            self.pos += 1;
        }
    }

    fn parse_escape(&mut self) -> Result<(), PosixRegexError> {
        debug_assert_eq!(self.peek(0), Some('\\'));
        if self.pos + 1 >= self.chars.len() {
            return Err(PosixRegexError::Escape);
        }
        let escaped = self.chars[self.pos + 1];
        if matches!(
            escaped,
            't' | 'n' | 'r' | 'f' | 'a' | 'e' | 'w' | 'W' | 's' | 'S' | 'd' | 'D'
        ) {
            self.pos += 2;
            return Ok(());
        }
        if escaped == 'Q' {
            // Literal quoting: metacharacters are inert through `\E` or the
            // end of the pattern. The final literal remains a repeatable
            // piece in TRE, but accepting the construction is all the
            // diagnostic parser has to decide here.
            self.pos += 2;
            while self.pos + 1 < self.chars.len() {
                if self.chars[self.pos] == '\\' && self.chars[self.pos + 1] == 'E' {
                    self.pos += 2;
                    return Ok(());
                }
                self.pos += 1;
            }
            self.pos = self.chars.len();
            return Ok(());
        }
        if escaped == 'x' {
            self.pos += 2;
            if self.peek(0) == Some('{') {
                self.pos += 1;
                while let Some(c) = self.peek(0) {
                    if c == '}' {
                        self.pos += 1;
                        return Ok(());
                    }
                    if !c.is_ascii_hexdigit() {
                        return Err(PosixRegexError::Brace);
                    }
                    self.pos += 1;
                }
                return Err(PosixRegexError::Brace);
            }
            let digits = self.peek(0).is_some_and(|c| c.is_ascii_hexdigit()) as usize
                + self.peek(1).is_some_and(|c| c.is_ascii_hexdigit()) as usize;
            self.pos += digits.min(if digits == 2 { 2 } else { 1 });
            return Ok(());
        }
        if escaped.is_ascii_digit() {
            self.max_backref = self.max_backref.max(escaped as i32 - '0' as i32);
        }
        self.pos += 2;
        Ok(())
    }

    fn parse_int(&mut self) -> i32 {
        let mut num: i64 = -1;
        let mut overflow = false;
        while let Some(c) = self.peek(0) {
            let Some(digit) = c.to_digit(10) else { break };
            if num < 0 {
                num = 0;
            }
            if num <= (i32::MAX as i64 - 9) / 10 {
                num = num * 10 + i64::from(digit);
            } else {
                overflow = true;
            }
            self.pos += 1;
        }
        if overflow { -1 } else { num as i32 }
    }

    /// tre-parse.c's bounded/approximate repetition grammar. POSIX's plain
    /// `{m}`, `{m,}`, and `{m,n}` forms are the common path; TRE also admits
    /// its approximate-match cost/count extensions inside the same braces.
    fn parse_bound(&mut self) -> Result<(), PosixRegexError> {
        const RE_DUP_MAX: i32 = 255;
        let initial = self.pos;
        let mut min = -1;
        if self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
            min = self.parse_int();
        }
        let mut max = min;
        if self.peek(0) == Some(',') {
            self.pos += 1;
            max = self.parse_int();
        }
        if (max >= 0 && min > max) || max > RE_DUP_MAX {
            return Err(PosixRegexError::BadBr);
        }

        // TRE's approximate repetition extensions. Spaces and commas are
        // separators in this subgrammar; tab is not a separator.
        let mut counts_set = false;
        let mut costs_set = false;
        let mut approximate = false;
        loop {
            let start = self.pos;
            if !counts_set {
                while self.pos + 1 < self.chars.len()
                    && let Some(ch) = self.peek(0)
                {
                    match ch {
                        '+' | '-' | '#' | '~' => {
                            self.pos += 1;
                            let _ = self.parse_int();
                            counts_set = true;
                            approximate = true;
                        }
                        ',' | ' ' => self.pos += 1,
                        '}' => break,
                        _ => break,
                    }
                }
            }
            if !costs_set {
                while self.pos + 1 < self.chars.len()
                    && let Some(ch) = self.peek(0)
                {
                    match ch {
                        '+' | ' ' => self.pos += 1,
                        '<' => {
                            self.pos += 1;
                            while self.peek(0) == Some(' ') {
                                self.pos += 1;
                            }
                            let _ = self.parse_int();
                            approximate = true;
                        }
                        ',' => {
                            self.pos += 1;
                            break;
                        }
                        c if c.is_ascii_digit() => {
                            let _ = self.parse_int();
                            match self.peek(0) {
                                Some('i' | 'd' | 's') => {
                                    self.pos += 1;
                                    costs_set = true;
                                    approximate = true;
                                }
                                _ => return Err(PosixRegexError::BadBr),
                            }
                        }
                        _ => break,
                    }
                }
            }
            if self.pos == start {
                break;
            }
        }

        // R's patched TRE rejects approximate count/cost parameters whenever
        // either endpoint of the underlying counted repetition exceeds one.
        // `{1+}`, `{0,1+}`, and `{1,+}` are accepted, while `{2-}`,
        // `{0,2+}`, and `{2,<1}` are REG_BADBR rather than hitting the
        // counted-repetition expansion assert from PR#14398. Unlimited upper
        // bounds remain representable as -1 here and are not rejected.
        if approximate && (min > 1 || max > 1) {
            return Err(PosixRegexError::BadBr);
        }
        if self.pos >= self.chars.len() {
            return Err(PosixRegexError::Brace);
        }
        if self.pos == initial || self.peek(0) != Some('}') {
            return Err(PosixRegexError::BadBr);
        }
        self.pos += 1;
        match self.peek(0) {
            Some('?') => self.pos += 1,
            Some('*' | '+') => return Err(PosixRegexError::BadRpt),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::regex::{PosixPattern, PosixRegexError, regex_search, validate_posix_ere};

    fn captures(pattern: &str, text: &str) -> Vec<Option<(usize, usize)>> {
        let chars: Vec<char> = text.chars().collect();
        PosixPattern::new(pattern)
            .find_captures(&chars, 0)
            .unwrap()
            .map(|found| found.captures)
            .unwrap_or_default()
    }

    #[test]
    fn posix_nested_repetition_captures() {
        assert_eq!(
            captures("((ab|[c-e]){1,3})+", "ababecab"),
            vec![Some((0, 8)), Some((4, 8)), Some((6, 8))]
        );
        assert_eq!(captures("(a|aa)*", "aaa"), vec![Some((0, 3)), Some((1, 3))]);
        assert_eq!(
            captures("(ba(na)*s )*", "bananas bas "),
            vec![Some((0, 12)), Some((8, 12)), None]
        );
        assert_eq!(
            captures("(a|aa){1,3}", "aaaa"),
            vec![Some((0, 4)), Some((3, 4))]
        );
        assert_eq!(
            captures("((a)?){2,}", "a"),
            vec![Some((0, 1)), Some((1, 1)), None]
        );
    }

    #[test]
    fn posix_repetition_expansion_capture_lattice() {
        // A required nullable copy captures the empty string and clears its
        // nested capture.
        assert_eq!(
            captures("((a)*){2,}", "aa"),
            vec![Some((0, 2)), Some((2, 2)), None]
        );
        // The optional star suffix exposes that empty final copy when the
        // required copies exactly consume the input...
        assert_eq!(
            captures("((a)?){2,}", "aa"),
            vec![Some((0, 2)), Some((2, 2)), None]
        );
        // ...but not after the suffix itself has consumed another iteration.
        assert_eq!(
            captures("((a)?){2,}", "aaa"),
            vec![Some((0, 3)), Some((2, 3)), Some((2, 3))]
        );
        // Expanded lower bounds divide input across copies before capture
        // length ties are considered.
        assert_eq!(
            captures("((a|aa)){2,}", "aaaa"),
            vec![Some((0, 4)), Some((3, 4)), Some((3, 4))]
        );
        // TRE intentionally lets the optional second copy of `a{1,2}` share
        // a compile-time position with the following `b` when the expansion
        // sits inside an unexpanded loop. Transitions therefore carry their
        // own symbols; collating one matcher per position would incorrectly
        // capture `a` in group two here.
        assert_eq!(
            captures("((a{1,2})*b)*", "abcd"),
            vec![Some((0, 2)), Some((0, 2)), None]
        );
    }

    #[test]
    fn posix_approximate_repetition_validation_oracle_lattice() {
        for pattern in [
            "a{2}", "a{2,}", "a{2,4}", "a{,4}", "a{1-}", "a{0,1+}", "a{1,+}", "a{1<1}",
        ] {
            assert_eq!(validate_posix_ere(pattern), Ok(()), "{pattern}");
        }
        for pattern in ["a{2-}", "a{2+}", "a{0,2+}", "a{1,2+}", "a{2,<1}"] {
            assert_eq!(
                validate_posix_ere(pattern),
                Err(PosixRegexError::BadBr),
                "{pattern}"
            );
        }
    }

    #[test]
    fn long_mandatory_runs_keep_the_final_capture_and_minimal_suffix() {
        for n in [47, 48, 63, 64, 65, 127, 128, 255] {
            let pat = format!("(a){{{n}}}.*?b");
            let input = format!("{}xbxb", "a".repeat(n));
            assert_eq!(validate_posix_ere(&pat), Ok(()));
            assert_eq!(
                captures(&pat, &input),
                vec![Some((0, n + 2)), Some((n - 1, n))]
            );
            assert_eq!(regex_search(&pat, &input[1..]), None);
            let grouped = format!("((aa|a){{{n}}})b");
            let exact = format!("{}b", "a".repeat(n));
            assert_eq!(
                captures(&grouped, &exact),
                vec![Some((0, n + 1)), Some((0, n)), Some((n - 1, n))]
            );
        }
    }

    #[test]
    fn tagged_search_is_independent_of_prefix_length() {
        for n in [121, 122, 123, 124, 125, 256, 512] {
            let prefix = "z".repeat(n);
            for (tail, end) in [("a.*?b", 2), ("a(.*)b", 3)] {
                let pattern = format!("{prefix}{tail}");
                assert_eq!(validate_posix_ere(&pattern), Ok(()));
                assert_eq!(
                    regex_search(&pattern, &format!("{prefix}abb")),
                    Some((0, n + end))
                );
                assert_eq!(regex_search(&pattern, &format!("{prefix}acc")), None);
            }
        }
        assert_eq!(regex_search("a{1}(.+?)b", "axbbbbbb"), Some((0, 4)));
        assert_eq!(regex_search("a{2}(.*)b", "aabb"), Some((0, 4)));
        for pat in ["(a|ab)+bc", "(a|ab)*bc"] {
            assert_eq!(regex_search(pat, "abc"), Some((0, 3)));
            assert_eq!(regex_search(pat, "abd"), None);
        }
        let pat = format!("a([{}].*)b", "b".repeat(150));
        assert_eq!(regex_search(&pat, "abb"), Some((0, 3)));
        assert_eq!(regex_search(&pat, "acc"), None);
        let literal = "z".repeat(8192);
        assert_eq!(regex_search(&literal, &literal), Some((0, literal.len())));
    }

    #[test]
    fn grouped_alternatives_and_zero_count_match_tre() {
        for pat in ["(a|ab)bc", "(a|ab){1}bc", "(a|ab)?bc"] {
            assert_eq!(regex_search(pat, "abc"), Some((0, 3)));
            assert_eq!(regex_search(pat, "abd"), None);
        }
        assert_eq!(regex_search("(a|ab){0}bc", "abc"), Some((1, 3)));
        assert_eq!(regex_search("(a{0})b", "abc"), Some((1, 2)));
        assert_eq!(
            captures("a(b(x){0})c", "abc"),
            vec![Some((0, 3)), Some((1, 2)), Some((0, 0))]
        );
        assert_eq!(
            captures("a(x){0}bc", "abc"),
            vec![Some((0, 3)), Some((0, 0))]
        );
        assert_eq!(regex_search("a*a*b", "aaaab"), Some((0, 5)));
        assert_eq!(regex_search("a*a*b", "aaaac"), None);
        let chain = "a?".repeat(4096);
        assert_eq!(validate_posix_ere(&chain), Err(PosixRegexError::Space));
        assert_eq!(regex_search(&chain, "a"), None);
    }

    #[test]
    fn reject_unsafe_tagged_compilations_before_expansion() {
        let deep = format!("{}a{}", "(".repeat(65), ")".repeat(65));
        assert_eq!(validate_posix_ere(&deep), Err(PosixRegexError::Space));
        for pat in ["((a{255}){255})+", "((a?){255})+"] {
            assert_eq!(validate_posix_ere(pat), Err(PosixRegexError::Space));
            assert!(PosixPattern::new(pat).find_captures(&[], 0).is_err());
        }
    }

    #[test]
    fn grouped_repetition_respects_its_suffix_and_minimal_marker() {
        let text = "A {{one}} and {{two}}";
        let key = PosixPattern::new(r"\{\{(.+?)\}\}");
        let chars: Vec<_> = text.chars().collect();
        assert_eq!(key.find(&chars, 0), Some((2, 9)));
        assert_eq!(key.find(&chars, 9), Some((14, 21)));
        assert_eq!(regex_search(r"\{\{(.+)\}\}", text), Some((2, 21)));
        assert_eq!(regex_search("a.*?b", "abb"), Some((0, 2)));
        assert_eq!(regex_search("a(.*?)b", "abb"), Some((0, 3)));
        assert_eq!(regex_search("a(.+?)b", "axbbbbbb"), Some((0, 4)));
        assert_eq!(regex_search("a(.+?)bb", "axbbbbbb"), Some((0, 6)));
        assert_eq!(regex_search("a((.+?))b", "axbb"), Some((0, 4)));
        assert_eq!(regex_search("(a?)*?b", "x"), None);
    }

    #[test]
    fn regex_core_surface() {
        assert_eq!(regex_search("a", "cat"), Some((1, 2)));
        assert_eq!(regex_search("a", "dog"), None);
        assert_eq!(regex_search("^a", "abc"), Some((0, 1)));
        assert_eq!(regex_search("^a", "bac"), None);
        assert_eq!(regex_search("c$", "abc"), Some((2, 3)));
        assert_eq!(regex_search("a.c", "abc"), Some((0, 3)));
        assert_eq!(regex_search("ab*", "abbb"), Some((0, 4)));
        assert_eq!(regex_search("[a-c]+", "abcabc"), Some((0, 6)));
        assert_eq!(regex_search("[^a-c]+", "abcxyz"), Some((3, 6)));
        assert_eq!(regex_search("x|y", "y"), Some((0, 1)));
        assert_eq!(regex_search("(ab)+", "abab"), Some((0, 4)));
        assert_eq!(regex_search("colou?r", "color"), Some((0, 5)));
    }
}
