//! Pure-Rust regex engine for the conformance surface — a backtracking
//! matcher over the POSIX ERE subset R's grep family exercises: literals,
//! `.` `*` `+` `?` quantifiers, bracket classes with ranges and negation,
//! `^` `$` anchors, `|` alternation, and `()` grouping. Leftmost-match
//! semantics exactly as POSIX requires for grep/regexpr.

/// One compiled pattern — the AST the matcher walks.
#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class {
        negate: bool,
        ranges: Vec<(char, char)>,
        chars: Vec<char>,
    },
    // greedy flag retained: POSIX ERE is uniformly greedy exactly as GNU
    // compiles it; the flag exists for the GNU extension surface the
    // engine does not yet implement.
    #[allow(dead_code)]
    Star(Box<Node>, bool),
    #[allow(dead_code)] // greediness flag — same POSIX-uniform semantics as Star
    Plus(Box<Node>, bool),
    Opt(Box<Node>),
    Repeat(Box<Node>, usize, usize),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    /// A capturing group. The index is the POSIX subexpression number,
    /// assigned in opening-parenthesis order; index zero is the whole match.
    Group(Box<Node>, usize),
    AnchorStart,
    AnchorEnd,
}

/// Parse a pattern string into the node tree, returning the tree and the
/// number of capturing groups.
fn parse_pattern(pattern: &str) -> (Node, usize) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut pos = 0usize;
    let mut next_group = 1usize;
    let node = parse_alternation(&chars, &mut pos, &mut next_group);
    (node, next_group - 1)
}

fn parse_alternation(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Node {
    let mut branches = vec![parse_concat(chars, pos, next_group)];
    while *pos < chars.len() && chars[*pos] == '|' {
        *pos += 1;
        branches.push(parse_concat(chars, pos, next_group));
    }
    if branches.len() == 1 {
        branches.pop().unwrap()
    } else {
        Node::Alt(branches)
    }
}

fn parse_concat(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Node {
    let mut nodes = Vec::new();
    while *pos < chars.len() && chars[*pos] != '|' && chars[*pos] != ')' {
        nodes.push(parse_quantified(chars, pos, next_group));
    }
    if nodes.len() == 1 {
        nodes.pop().unwrap()
    } else {
        Node::Concat(nodes)
    }
}

fn parse_quantified(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Node {
    let atom = parse_atom(chars, pos, next_group);
    if *pos >= chars.len() {
        return atom;
    }
    match chars[*pos] {
        '*' => {
            *pos += 1;
            let greedy = !consume_question(chars, pos);
            Node::Star(Box::new(atom), greedy)
        }
        '+' => {
            *pos += 1;
            let greedy = !consume_question(chars, pos);
            Node::Plus(Box::new(atom), greedy)
        }
        '?' => {
            *pos += 1;
            Node::Opt(Box::new(atom))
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
            Node::Repeat(Box::new(atom), min, max)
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

fn parse_atom(chars: &[char], pos: &mut usize, next_group: &mut usize) -> Node {
    if *pos >= chars.len() {
        return Node::Concat(vec![]);
    }
    match chars[*pos] {
        '(' => {
            *pos += 1;
            let group = *next_group;
            *next_group += 1;
            let inner = parse_alternation(chars, pos, next_group);
            if *pos < chars.len() && chars[*pos] == ')' {
                *pos += 1;
            }
            Node::Group(Box::new(inner), group)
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
            }
        }
        '.' => {
            *pos += 1;
            Node::Any
        }
        '^' => {
            *pos += 1;
            Node::AnchorStart
        }
        '$' => {
            *pos += 1;
            Node::AnchorEnd
        }
        '\\' => {
            *pos += 1;
            if *pos < chars.len() {
                let c = chars[*pos];
                *pos += 1;
                // TRE's class escapes exactly as GNU compiles them — the
                // whitespace, digit and word lattices R's patterns read.
                match c {
                    's' => Node::Class {
                        negate: false,
                        ranges: vec![],
                        chars: vec![' ', '\t', '\n', '\r', '\x0b', '\x0c'],
                    },
                    'S' => Node::Class {
                        negate: true,
                        ranges: vec![],
                        chars: vec![' ', '\t', '\n', '\r', '\x0b', '\x0c'],
                    },
                    'd' => Node::Class {
                        negate: false,
                        ranges: vec![('0', '9')],
                        chars: vec![],
                    },
                    'D' => Node::Class {
                        negate: true,
                        ranges: vec![('0', '9')],
                        chars: vec![],
                    },
                    'w' => Node::Class {
                        negate: false,
                        ranges: vec![('a', 'z'), ('A', 'Z'), ('0', '9')],
                        chars: vec!['_'],
                    },
                    'W' => Node::Class {
                        negate: true,
                        ranges: vec![('a', 'z'), ('A', 'Z'), ('0', '9')],
                        chars: vec!['_'],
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

/// Leftmost search: the longest match at the leftmost starting position —
/// POSIX semantics. Returns (start, end) byte-free char positions when found.
/// POSIX class expansion exactly as TRE arranges — the `[:name:]` tokens
/// inside bracket expressions expanding to their character arrangements
/// exactly as POSIX arranges, composing correctly whether standing alone
/// or nested inside larger classes.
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
            out = out.replacen(&token, expansion, 1);
        }
    }
    out
}

pub fn regex_search(pattern: &str, text: &str) -> Option<(usize, usize)> {
    PosixPattern::new(pattern).find(&text.chars().collect::<Vec<_>>(), 0)
}

/// A compiled extended regular expression reused for successive matches.
pub struct PosixPattern {
    node: Node,
    group_count: usize,
}

impl PosixPattern {
    pub fn new(pattern: &str) -> Self {
        let (node, group_count) = parse_pattern(&expand_posix_classes(pattern));
        Self { node, group_count }
    }

    pub fn find(&self, chars: &[char], offset: usize) -> Option<(usize, usize)> {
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
        _ => match_at(&Node::Concat(vec![node.clone()]), chars, start),
    }
}

fn match_concat(nodes: &[Node], chars: &[char], pos: usize) -> Option<usize> {
    if nodes.is_empty() {
        return Some(pos);
    }
    match &nodes[0] {
        Node::Star(inner, _) | Node::Plus(inner, _) | Node::Repeat(inner, _, _) => {
            let (min, max) = match &nodes[0] {
                Node::Plus(_, _) => (1, usize::MAX),
                Node::Repeat(_, min, max) => (*min, *max),
                _ => (0, usize::MAX),
            };
            let mut positions = vec![pos];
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
                positions.push(next);
                current = next;
            }
            positions
                .get(min..)?
                .iter()
                .rev()
                .find_map(|&end| match_concat(&nodes[1..], chars, end))
        }
        Node::Opt(inner) => {
            if let Some(next) = match_single(inner, chars, pos)
                && let Some(end) = match_concat(&nodes[1..], chars, next)
            {
                return Some(end);
            }
            match_concat(&nodes[1..], chars, pos)
        }
        other => {
            let next = match_single_node(other, chars, pos)?;
            match_concat(&nodes[1..], chars, next)
        }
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
        } => {
            if pos >= chars.len() {
                return None;
            }
            let c = chars[pos];
            let inside =
                class_chars.contains(&c) || ranges.iter().any(|(lo, hi)| c >= *lo && c <= *hi);
            if inside != *negate {
                Some(pos + 1)
            } else {
                None
            }
        }
        Node::AnchorStart => {
            if pos == 0 {
                Some(pos)
            } else {
                None
            }
        }
        Node::AnchorEnd => {
            if pos == chars.len() {
                Some(pos)
            } else {
                None
            }
        }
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
        Node::Opt(inner) => match match_single(inner, chars, pos) {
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

/// The capture matcher deliberately bounds its state space. On overflow the
/// caller can fall back to the less precise leftmost-first engine instead of
/// turning a valid regexp into a runtime error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSearchOverflow;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CaptureState {
    end: usize,
    captures: CaptureSpans,
}

const MAX_CAPTURE_STATES: usize = 4096;

fn push_capture_state(
    states: &mut Vec<CaptureState>,
    seen: &mut std::collections::HashSet<CaptureState>,
    state: CaptureState,
) -> Result<(), CaptureSearchOverflow> {
    if seen.insert(state.clone()) {
        if states.len() >= MAX_CAPTURE_STATES {
            return Err(CaptureSearchOverflow);
        }
        states.push(state);
    }
    Ok(())
}

fn capture_state(end: usize, captures: &CaptureSpans) -> CaptureState {
    CaptureState {
        end,
        captures: captures.clone(),
    }
}

/// Enumerate the reachable end positions and capture states for `node` at
/// `pos`. Repetition capture overwriting makes the distinct-state space far
/// smaller than the parse space even though the underlying grammar is highly
/// ambiguous; the explicit cap is a safety valve for pathological cases.
fn match_capture_node(
    node: &Node,
    chars: &[char],
    pos: usize,
    captures: &CaptureSpans,
) -> Result<Vec<CaptureState>, CaptureSearchOverflow> {
    match node {
        Node::Char(c) => Ok(if pos < chars.len() && chars[pos] == *c {
            vec![capture_state(pos + 1, captures)]
        } else {
            Vec::new()
        }),
        Node::Any => Ok(if pos < chars.len() {
            vec![capture_state(pos + 1, captures)]
        } else {
            Vec::new()
        }),
        Node::Class {
            negate,
            ranges,
            chars: class_chars,
        } => {
            if pos >= chars.len() {
                return Ok(Vec::new());
            }
            let c = chars[pos];
            let inside =
                class_chars.contains(&c) || ranges.iter().any(|(lo, hi)| c >= *lo && c <= *hi);
            Ok(if inside != *negate {
                vec![capture_state(pos + 1, captures)]
            } else {
                Vec::new()
            })
        }
        Node::AnchorStart => Ok(if pos == 0 {
            vec![capture_state(pos, captures)]
        } else {
            Vec::new()
        }),
        Node::AnchorEnd => Ok(if pos == chars.len() {
            vec![capture_state(pos, captures)]
        } else {
            Vec::new()
        }),
        Node::Concat(nodes) => match_capture_concat(nodes, chars, pos, captures),
        Node::Alt(branches) => {
            let mut states = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut prior_branch_ends = std::collections::HashSet::new();
            for branch in branches {
                let branch_states = match_capture_node(branch, chars, pos, captures)?;
                let mut this_branch_ends = std::collections::HashSet::new();
                for state in branch_states {
                    this_branch_ends.insert(state.end);
                    // POSIX alternation is longest-first, but when two
                    // branches cover exactly the same span the earlier branch
                    // wins regardless of capture participation inside the
                    // later branch.
                    if !prior_branch_ends.contains(&state.end) {
                        push_capture_state(&mut states, &mut seen, state)?;
                    }
                }
                prior_branch_ends.extend(this_branch_ends);
            }
            Ok(states)
        }
        Node::Group(inner, group) => {
            // A new participation of an outer group is also a new opportunity
            // for every nested group. Captures from a previous iteration do
            // not leak into an iteration where the nested group is absent.
            let mut entry = captures.clone();
            reset_nested_captures(inner, &mut entry);
            let inner_states = match_capture_node(inner, chars, pos, &entry)?;
            let mut states = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for mut state in inner_states {
                if *group < state.captures.len() {
                    state.captures[*group] = Some((pos, state.end));
                }
                push_capture_state(&mut states, &mut seen, state)?;
            }
            Ok(states)
        }
        Node::Star(inner, _) => {
            match_capture_repetition(inner, 0, usize::MAX, false, chars, pos, captures)
        }
        Node::Plus(inner, _) => {
            match_capture_repetition(inner, 1, usize::MAX, false, chars, pos, captures)
        }
        Node::Opt(inner) => match_capture_repetition(inner, 0, 1, true, chars, pos, captures),
        Node::Repeat(inner, min, max) => {
            match_capture_repetition(inner, *min, *max, *max != usize::MAX, chars, pos, captures)
        }
    }
}

fn node_nullable(node: &Node) -> bool {
    match node {
        Node::Char(_) | Node::Any | Node::Class { .. } => false,
        Node::AnchorStart | Node::AnchorEnd => true,
        Node::Concat(nodes) => nodes.iter().all(node_nullable),
        Node::Alt(nodes) => nodes.iter().any(node_nullable),
        Node::Group(inner, _) => node_nullable(inner),
        Node::Star(..) | Node::Opt(_) => true,
        Node::Plus(inner, _) => node_nullable(inner),
        Node::Repeat(inner, min, _) => *min == 0 || node_nullable(inner),
    }
}

fn reset_nested_captures(node: &Node, captures: &mut CaptureSpans) {
    match node {
        Node::Group(inner, group) => {
            if *group < captures.len() {
                captures[*group] = None;
            }
            reset_nested_captures(inner, captures);
        }
        Node::Star(inner, _)
        | Node::Plus(inner, _)
        | Node::Opt(inner)
        | Node::Repeat(inner, ..) => {
            reset_nested_captures(inner, captures);
        }
        Node::Concat(nodes) | Node::Alt(nodes) => {
            for node in nodes {
                reset_nested_captures(node, captures);
            }
        }
        _ => {}
    }
}

fn match_capture_concat(
    nodes: &[Node],
    chars: &[char],
    pos: usize,
    captures: &CaptureSpans,
) -> Result<Vec<CaptureState>, CaptureSearchOverflow> {
    let mut states = vec![capture_state(pos, captures)];
    for node in nodes {
        let mut next = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for state in &states {
            for ending in match_capture_node(node, chars, state.end, &state.captures)? {
                push_capture_state(&mut next, &mut seen, ending)?;
            }
        }
        states = next;
        if states.is_empty() {
            break;
        }
    }
    Ok(states)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct RepetitionState {
    end: usize,
    captures: CaptureSpans,
    empty_locked: bool,
    optional_productive: bool,
    productive_any: bool,
    lengths: Vec<usize>,
}

fn push_repetition_state(
    states: &mut Vec<RepetitionState>,
    seen: &mut std::collections::HashSet<RepetitionState>,
    state: RepetitionState,
) -> Result<(), CaptureSearchOverflow> {
    if seen.insert(state.clone()) {
        if states.len() >= MAX_CAPTURE_STATES {
            return Err(CaptureSearchOverflow);
        }
        states.push(state);
    }
    Ok(())
}

fn match_capture_repetition(
    inner: &Node,
    min: usize,
    max: usize,
    finite_bounded: bool,
    chars: &[char],
    pos: usize,
    captures: &CaptureSpans,
) -> Result<Vec<CaptureState>, CaptureSearchOverflow> {
    let initial = RepetitionState {
        end: pos,
        captures: captures.clone(),
        empty_locked: false,
        optional_productive: false,
        productive_any: false,
        lengths: Vec::new(),
    };
    let mut current = vec![initial];
    let mut raw = Vec::new();
    let mut raw_seen = std::collections::HashSet::new();
    let mut count = 0usize;
    // Width sequences are only ordering evidence for counted repetitions
    // and expanded lower bounds. Direct `*`/`+` loops leave all capture
    // decompositions visible; retaining a width vector there would only
    // split otherwise identical capture states and can trip the search cap
    // on long inputs.
    let track_lengths = finite_bounded || min >= 2;

    loop {
        if count >= min {
            for state in &current {
                push_repetition_state(&mut raw, &mut raw_seen, state.clone())?;
            }
        }
        if count >= max || current.is_empty() {
            break;
        }

        let mut next = Vec::new();
        let mut next_seen = std::collections::HashSet::new();
        for state in &current {
            for outcome in match_capture_node(inner, chars, state.end, &state.captures)? {
                let width = outcome.end - state.end;
                let mut lengths = state.lengths.clone();
                if track_lengths {
                    lengths.push(width);
                }
                let required = count < min;
                if width == 0 {
                    // Empty iterations terminate the productive part of a
                    // repetition. Required copies may be empty regardless of
                    // earlier empty copies (`(a?){2}` on the empty string).
                    // In an unbounded optional suffix, however, TRE admits a
                    // trailing empty iteration only in the expanded-copy
                    // frontier cases described below; after productive suffix
                    // iterations the empty iteration is suppressed as a
                    // loop-cutoff hazard. This distinction is visible in
                    // capture resets: `((a)?){2,}` resets on "aa" but not on
                    // "aaa".
                    let productive_total = if track_lengths {
                        state.lengths.iter().filter(|width| **width != 0).count()
                    } else {
                        usize::from(state.productive_any)
                    };
                    let admit = if required {
                        true
                    } else if max == usize::MAX {
                        // A one-copy unbounded repetition is TRE's iterative
                        // `+`/`{1,}` form and suppresses the trailing empty
                        // iteration after progress. Lower bounds of two or
                        // more are expanded copies followed by a star; that
                        // star exposes one empty iteration when the required
                        // copies have only just consumed the input, but not
                        // after the optional suffix itself has progressed.
                        if state.optional_productive {
                            false
                        } else if min <= 1 {
                            productive_total == 0
                        } else {
                            productive_total <= min
                        }
                    } else {
                        true
                    };
                    if admit && (!state.empty_locked || count + 1 <= min) {
                        push_repetition_state(
                            &mut next,
                            &mut next_seen,
                            RepetitionState {
                                end: outcome.end,
                                captures: outcome.captures,
                                empty_locked: true,
                                optional_productive: state.optional_productive,
                                productive_any: state.productive_any,
                                lengths,
                            },
                        )?;
                    }
                } else if !state.empty_locked {
                    push_repetition_state(
                        &mut next,
                        &mut next_seen,
                        RepetitionState {
                            end: outcome.end,
                            captures: outcome.captures,
                            empty_locked: false,
                            optional_productive: state.optional_productive || !required,
                            productive_any: true,
                            lengths,
                        },
                    )?;
                }
            }
        }
        current = next;
        count += 1;
    }

    // Repetition width sequences are the part of TRE's expansion order that
    // survives after capture overwriting. Unbounded repetitions are greedy in
    // their earliest iteration; a trailing empty iteration is an extension of
    // the sequence. Counted repetitions of a non-nullable atom additionally
    // prefer using more expanded copies when input can be divided among them,
    // while nullable atoms already expose their expansion order through the
    // widths themselves.
    let inner_nullable = node_nullable(inner);
    // Zero/one-copy unbounded repetitions behave like TRE's direct `*`/`+`
    // loops: all iteration decompositions remain visible to POSIX submatch
    // comparison. Lower bounds of two or more are expanded copies and expose
    // the same count preference as bounded repetitions. Nullable repeated
    // atoms are an exception once two copies are required: their first copy
    // is itself greedy, so width order dominates instead of being reshuffled
    // merely to increase the copy count.
    let count_first = min >= 1 && (!inner_nullable || min == 1);
    let compare_lengths = |a: &[usize], b: &[usize]| {
        if count_first {
            let positive_a = a.iter().filter(|width| **width != 0).count();
            let positive_b = b.iter().filter(|width| **width != 0).count();
            let ordering = positive_a.cmp(&positive_b);
            if ordering != std::cmp::Ordering::Equal {
                return ordering;
            }
        }
        for (width_a, width_b) in a.iter().zip(b.iter()) {
            let ordering = width_a.cmp(width_b);
            if ordering != std::cmp::Ordering::Equal {
                return ordering;
            }
        }
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Equal => std::cmp::Ordering::Equal,
            std::cmp::Ordering::Greater => {
                if finite_bounded {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Greater
                }
            }
            std::cmp::Ordering::Less => {
                if finite_bounded {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                }
            }
        }
    };
    if !finite_bounded && min <= 1 {
        let mut states = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for state in raw {
            push_capture_state(
                &mut states,
                &mut seen,
                CaptureState {
                    end: state.end,
                    captures: state.captures,
                },
            )?;
        }
        return Ok(states);
    }

    let mut dominant: Vec<(usize, Vec<usize>, Vec<RepetitionState>)> = Vec::new();
    for state in raw {
        let key = state.lengths.clone();
        if let Some((_, best_key, states)) =
            dominant.iter_mut().find(|(end, _, _)| *end == state.end)
        {
            match compare_lengths(&key, best_key) {
                std::cmp::Ordering::Greater => {
                    *best_key = key;
                    states.clear();
                    states.push(state);
                }
                std::cmp::Ordering::Equal => states.push(state),
                std::cmp::Ordering::Less => {}
            }
        } else {
            dominant.push((state.end, key, vec![state]));
        }
    }

    let mut states = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, _, group) in dominant {
        for state in group {
            push_capture_state(
                &mut states,
                &mut seen,
                CaptureState {
                    end: state.end,
                    captures: state.captures,
                },
            )?;
        }
    }
    Ok(states)
}

fn capture_span_key(span: Option<(usize, usize)>) -> (usize, usize, usize) {
    match span {
        // A null string is longer than no match at all; longer spans win,
        // and a later span wins the repeated-capture tie.
        Some((start, end)) => (1, end - start, start),
        None => (0, 0, 0),
    }
}

fn compare_capture_spans(a: &CaptureSpans, b: &CaptureSpans) -> std::cmp::Ordering {
    for group in 1..a.len().max(b.len()) {
        let ordering = capture_span_key(a.get(group).copied().flatten())
            .cmp(&capture_span_key(b.get(group).copied().flatten()));
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
    }
    std::cmp::Ordering::Equal
}

fn capture_match_at(
    node: &Node,
    chars: &[char],
    start: usize,
    group_count: usize,
) -> Result<Option<(usize, CaptureSpans)>, CaptureSearchOverflow> {
    let captures = vec![None; group_count + 1];
    let states = match_capture_node(node, chars, start, &captures)?;
    let Some(max_end) = states.iter().map(|state| state.end).max() else {
        return Ok(None);
    };
    let best = states
        .iter()
        .filter(|state| state.end == max_end)
        .max_by(|a, b| compare_capture_spans(&a.captures, &b.captures));
    Ok(best.map(|state| (state.end, state.captures.clone())))
}

impl PosixPattern {
    /// Leftmost-longest search with POSIX capture positions. Character
    /// positions are used throughout; callers perform any byte conversion
    /// their interface requires.
    pub fn find_captures(
        &self,
        chars: &[char],
        offset: usize,
    ) -> Result<Option<PosixCaptureMatch>, CaptureSearchOverflow> {
        for start in offset..=chars.len() {
            let Some((end, mut captures)) =
                capture_match_at(&self.node, chars, start, self.group_count)?
            else {
                continue;
            };
            captures[0] = Some((start, end));
            return Ok(Some(PosixCaptureMatch {
                start,
                end,
                captures,
            }));
        }
        Ok(None)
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

/// TRE's POSIX compile-time diagnostic lattice. The discriminants mirror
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
/// acceptance lattice (including its empty-atom treatment of leading
/// repetition operators, TRE's `(?...)` extensions, and its approximate-
/// repetition grammar) without building the matching automaton.
pub fn validate_posix_ere(pattern: &str) -> Result<(), PosixRegexError> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut parser = TreSyntaxParser {
        chars: &chars,
        pos: 0,
        depth: 0,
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
    Ok(())
}

struct TreSyntaxParser<'a> {
    chars: &'a [char],
    pos: usize,
    depth: i32,
    submatches: i32,
    max_backref: i32,
}

impl TreSyntaxParser<'_> {
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    /// Parse branches until the end of the pattern or the closing `)` of
    /// the innermost open group. TRE deliberately treats a top-level `)`
    /// as a literal; only a positive parenthesis depth terminates a RE.
    fn parse_re(&mut self) -> Result<(), PosixRegexError> {
        while !self.at_end() {
            match self.peek(0).unwrap() {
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
        debug_assert_eq!(self.peek(0), Some('('));
        if self.peek(1) != Some('?') {
            self.pos += 1;
            self.depth += 1;
            self.submatches += 1;
            return self.parse_re();
        }

        // TRE's Perl-like `(?...)` extension lattice: only i/n/r/U flags,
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
                && self.peek(2) != Some(']')
            {
                let min = c;
                let max = self.peek(2).unwrap();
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
                if !matches!(
                    name.as_str(),
                    "alnum"
                        | "alpha"
                        | "blank"
                        | "cntrl"
                        | "digit"
                        | "graph"
                        | "lower"
                        | "print"
                        | "punct"
                        | "space"
                        | "upper"
                        | "xdigit"
                ) {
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
        let mut explicit_max = false;
        if self.peek(0) == Some(',') {
            explicit_max = true;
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
        loop {
            let start = self.pos;
            if !counts_set {
                while self.pos + 1 < self.chars.len() {
                    match self.peek(0).unwrap() {
                        '+' | '-' | '#' | '~' => {
                            self.pos += 1;
                            let _ = self.parse_int();
                            if self.chars[self.pos - 1] != '~' {
                                // The operator itself was consumed before the
                                // number; inspect it by rewinding conceptually.
                            }
                            counts_set = true;
                        }
                        ',' | ' ' => self.pos += 1,
                        '}' => break,
                        _ => break,
                    }
                }
            }
            if !costs_set {
                while self.pos + 1 < self.chars.len() {
                    match self.peek(0).unwrap() {
                        '+' | ' ' => self.pos += 1,
                        '<' => {
                            self.pos += 1;
                            while self.peek(0) == Some(' ') {
                                self.pos += 1;
                            }
                            let _ = self.parse_int();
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

        // Empirically TRE rejects approximate count/cost operators after an
        // explicit maximum repetition (`{1,2+}`), while accepting them in
        // place of the maximum (`{1,+}`) or without a comma (`{1+}`).
        if explicit_max
            && max >= 0
            && self.chars[initial..self.pos]
                .iter()
                .any(|c| matches!(c, '+' | '-' | '#' | '~' | '<'))
        {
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
    use crate::regex::{PosixPattern, regex_search};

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
