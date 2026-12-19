//! Tagged-NFA compilation and parallel matching for POSIX capture semantics.
//!
//! This follows the tagged-NFA pipeline in R's bundled TRE implementation:
//! submatch boundary tags are numbered in TRE's catenation order, counted
//! repetitions are expanded, nullable epsilon paths are folded into transition
//! tag/assertion lists, and parallel paths reaching one state are ordered
//! lexicographically by tag number. The tag order is deliberately not group
//! number order; preserving that distinction is what makes adjacent
//! alternation boundaries agree with the GNU/TRE oracle.

use crate::regex::{Anchor, CaptureSpans, Classes, Node, PosixCaptureMatch};

#[derive(Debug, Clone, PartialEq, Eq)]
enum TaggedSymbol {
    Char(char),
    Any,
    Class {
        negate: bool,
        classes: Classes,
        ranges: Vec<(char, char)>,
        chars: Vec<char>,
    },
    Final,
}

impl TaggedSymbol {
    fn child_bytes(&self) -> usize {
        match self {
            Self::Class { ranges, chars, .. } => {
                ranges.len() * size_of::<(char, char)>() + chars.len() * size_of::<char>()
            }
            _ => 0,
        }
    }

    fn matches(&self, c: char) -> bool {
        match self {
            Self::Char(expected) => *expected == c,
            Self::Any => true,
            Self::Class {
                negate,
                ranges,
                chars,
                classes,
            } => {
                let inside = classes.matches(c, ranges, chars);
                inside != *negate
            }
            Self::Final => false,
        }
    }
}

#[derive(Debug, Clone)]
enum TaggedLiteral {
    Empty,
    Tag(usize),
    Assertion(u8),
    Symbol {
        symbol: TaggedSymbol,
        position: usize,
    },
}

#[derive(Debug, Clone)]
enum TaggedKind {
    Literal(TaggedLiteral),
    Concat(usize, usize),
    Union(usize, usize),
    Iteration { arg: usize, min: usize, max: usize },
}

#[derive(Debug, Clone)]
struct TaggedNode {
    kind: TaggedKind,
    submatch_id: Option<usize>,
    num_submatches: usize,
    num_tags: usize,
    minimal: bool,
    nullable: bool,
    firstpos: Vec<PosAndTags>,
    lastpos: Vec<PosAndTags>,
}

impl TaggedNode {
    fn new(kind: TaggedKind) -> Self {
        Self {
            kind,
            submatch_id: None,
            num_submatches: 0,
            num_tags: 0,
            minimal: false,
            nullable: false,
            firstpos: Vec::new(),
            lastpos: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PosAndTags {
    position: usize,
    symbol: TaggedSymbol,
    tags: Vec<usize>,
    assertions: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagDirection {
    Minimize,
    Maximize,
}

#[derive(Debug, Clone)]
struct NfaTransition {
    dest: usize,
    symbol: TaggedSymbol,
    tags: Vec<usize>,
    assertions: u8,
}

#[derive(Debug, Clone)]
struct SubmatchTags {
    start: usize,
    end: usize,
    parents: Vec<usize>,
}

#[derive(Debug)]
pub(crate) struct TaggedNfa {
    transitions: Vec<Vec<NfaTransition>>,
    initial: Vec<PosAndTags>,
    final_state: usize,
    num_tags: usize,
    end_tag: usize,
    tag_directions: Vec<TagDirection>,
    submatches: Vec<SubmatchTags>,
    minimal_tags: Vec<(usize, usize)>,
}

// Preflight the expensive parts of the tagged compiler before making any
// counted copies. First/last lists are cloned at each ancestor; transitions
// cross the last positions of a prefix with the first positions of its suffix.
// All arithmetic saturates, including nested repeat products.
#[derive(Clone, Copy, Default)]
struct Size {
    nodes: usize,
    depth: usize,
    first: usize,
    last: usize,
    nullable: bool,
    lists: usize,
    edges: usize,
    tags: usize,
}

impl Size {
    fn leaf(symbols: usize) -> Self {
        let levels = symbols.max(1).next_power_of_two().ilog2() as usize;
        Self {
            // A nonempty bracket union has n leaves and n-1 joins.
            nodes: symbols.saturating_mul(2).saturating_sub(1).max(1),
            depth: levels + 1,
            first: symbols,
            last: symbols,
            nullable: symbols == 0,
            lists: symbols.saturating_mul(2 * (levels + 1)),
            ..Self::default()
        }
    }

    fn pair(self, right: Self, union: bool) -> Self {
        let first = if union || self.nullable {
            self.first.saturating_add(right.first)
        } else {
            self.first
        };
        let last = if union || right.nullable {
            self.last.saturating_add(right.last)
        } else {
            right.last
        };
        let cross = if union {
            0
        } else {
            self.last.saturating_mul(right.first)
        };
        Self {
            nodes: self.nodes.saturating_add(right.nodes).saturating_add(1),
            depth: self.depth.max(right.depth).saturating_add(1),
            nullable: if union {
                self.nullable || right.nullable
            } else {
                self.nullable && right.nullable
            },
            first,
            last,
            lists: self
                .lists
                .saturating_add(right.lists)
                .saturating_add(first)
                .saturating_add(last),
            edges: self.edges.saturating_add(right.edges).saturating_add(cross),
            tags: self
                .tags
                .saturating_add(right.tags)
                .saturating_add(if union { 3 } else { 0 }),
        }
    }

    fn repeat(self, min: usize, max: usize) -> Self {
        // Optional copies produce both a union and a concatenation.
        let copies = if max == usize::MAX && min <= 1 {
            1
        } else if max == usize::MAX {
            min.saturating_add(1)
        } else {
            max
        }
        .max(1);
        let nullable = min == 0 || self.nullable;
        let multiplier = if nullable { copies } else { 1 };
        let first = self.first.saturating_mul(multiplier);
        let last = self.last.saturating_mul(if self.nullable {
            copies
        } else {
            copies.saturating_sub(min).saturating_add(1)
        });
        // Measure recursion separately from storage. The depth estimate
        // includes ceil(log2(min)) mandatory levels, two levels per
        // optional copy, and the join between the two sequences.
        let required_depth = (usize::BITS - min.saturating_sub(1).leading_zeros()) as usize;
        let optional_depth = copies.saturating_sub(min).saturating_mul(2);
        let levels = required_depth.max(optional_depth).saturating_add(2);
        // A fixed run adds one template and k copies, k-1 joins
        // and the original iteration node. Optional tails additionally
        // need empty literals and unions.
        let (nodes, extra) = if min == max && min > 1 {
            (
                self.nodes
                    .saturating_mul(copies.saturating_add(1))
                    .saturating_add(copies),
                copies - 1,
            )
        } else {
            (
                self.nodes.saturating_add(3).saturating_mul(copies),
                copies.saturating_mul(2),
            )
        };
        Self {
            nodes,
            depth: self.depth.saturating_add(levels),
            first,
            last,
            nullable,
            lists: self
                .lists
                .saturating_mul(copies)
                .saturating_add(first.saturating_add(last).saturating_mul(extra)),
            edges: self
                .edges
                .saturating_mul(copies)
                .saturating_add(first.saturating_mul(last).saturating_mul(copies)),
            tags: self.tags.saturating_add(1),
        }
    }

    fn measure(node: &Node) -> Self {
        match node {
            Node::Char(_) | Node::Any => Self::leaf(1),
            Node::Class {
                negate,
                ranges,
                chars,
                ..
            } => Self::leaf((chars.len() + ranges.len() + if *negate { 2 } else { 0 }).max(1)),
            Node::Backref(_) => Self {
                depth: usize::MAX,
                ..Self::leaf(1)
            },
            Node::Anchor(_) => Self::leaf(0),
            Node::Group(inner, _) => {
                let mut s = Self::measure(inner);
                s.tags = s.tags.saturating_add(2);
                s.depth = s.depth.saturating_add(2);
                s.nodes = s.nodes.saturating_add(4);
                s
            }
            Node::Star(inner, _) => Self::measure(inner).repeat(0, usize::MAX),
            Node::Plus(inner, _) => Self::measure(inner).repeat(1, usize::MAX),
            Node::Opt(inner, _) => Self::measure(inner).repeat(0, 1),
            Node::Repeat(inner, min, max, _) => Self::measure(inner).repeat(*min, *max),
            Node::Alt(parts) => parts
                .iter()
                .map(Self::measure)
                .reduce(|l, r| l.pair(r, true))
                .unwrap_or_else(|| Self::leaf(0)),
            Node::Concat(parts) => crate::regex::atom_runs(parts)
                .map(|run| {
                    let mut s = Self::measure(&run[0]);
                    let mut depth = s.depth;
                    for atom in &run[1..] {
                        let next = Self::measure(atom);
                        depth = depth.max(next.depth);
                        s = s.pair(next, false);
                    }
                    s.depth = depth.saturating_add(run.len().next_power_of_two().ilog2() as usize);
                    s
                })
                .reduce(|l, r| l.pair(r, false))
                .unwrap_or_else(|| Self::leaf(0)),
        }
    }
}

pub(crate) fn fits_workspace(node: &Node) -> bool {
    workspace_bytes(node).is_some()
}

pub(crate) fn workspace_bytes(node: &Node) -> Option<usize> {
    // The grep-family compile budget is 4 MiB. Include the two tree
    // generations, transient copies, tag vectors and transition storage.
    let s = Size::measure(node);
    let entry = 192usize.saturating_add(s.tags.saturating_mul(2 * size_of::<usize>()));
    let lists = s.lists.saturating_add(s.edges).saturating_add(s.last);
    let bytes = s
        .nodes
        .saturating_mul(768)
        .saturating_add(lists.saturating_mul(entry));
    (s.depth <= 96 && bytes <= 4 * 1024 * 1024).then_some(bytes)
}

fn balance(mut ids: Vec<usize>, mut join: impl FnMut(usize, usize) -> usize) -> usize {
    while ids.len() > 1 {
        let n = ids.len();
        for i in 0..n / 2 {
            ids[i] = join(ids[2 * i], ids[2 * i + 1]);
        }
        if !n.is_multiple_of(2) {
            ids[n / 2] = ids[n - 1];
        }
        ids.truncate(n.div_ceil(2));
    }
    ids[0]
}

struct TreeBuilder {
    nodes: Vec<TaggedNode>,
    next_position: usize,
}

impl TreeBuilder {
    fn push(&mut self, kind: TaggedKind) -> usize {
        let num_submatches = match &kind {
            TaggedKind::Literal(_) => 0,
            TaggedKind::Concat(left, right) | TaggedKind::Union(left, right) => {
                self.nodes[*left].num_submatches + self.nodes[*right].num_submatches
            }
            TaggedKind::Iteration { arg, .. } => self.nodes[*arg].num_submatches,
        };
        let id = self.nodes.len();
        let mut node = TaggedNode::new(kind);
        node.num_submatches = num_submatches;
        self.nodes.push(node);
        id
    }

    fn symbol(&mut self, symbol: TaggedSymbol) -> usize {
        let position = self.next_position;
        self.next_position += 1;
        self.symbol_at(symbol, position)
    }

    fn symbol_at(&mut self, symbol: TaggedSymbol, position: usize) -> usize {
        self.push(TaggedKind::Literal(TaggedLiteral::Symbol {
            symbol,
            position,
        }))
    }

    // TRE does not compile a bracket expression as one atom in the syntax
    // tree. Each alternative range is a separate literal, all sharing one
    // position, joined in the same order by a balanced union. Sharing is
    // invisible, but becomes observable when counted-repetition expansion
    // makes positions overlap inside nested loops.
    fn class_symbols(negate: bool, ranges: &[(char, char)], chars: &[char]) -> Vec<TaggedSymbol> {
        let range_symbol = |lo: char, hi: char| {
            if lo == hi {
                TaggedSymbol::Char(lo)
            } else {
                TaggedSymbol::Class {
                    classes: Classes::default(),
                    negate: false,
                    ranges: vec![(lo, hi)],
                    chars: vec![],
                }
            }
        };
        if !negate {
            let mut symbols: Vec<TaggedSymbol> =
                chars.iter().map(|c| TaggedSymbol::Char(*c)).collect();
            symbols.extend(ranges.iter().map(|(lo, hi)| range_symbol(*lo, *hi)));
            return symbols;
        }

        let mut intervals: Vec<(u32, u32)> = Vec::new();
        for c in chars {
            intervals.push((*c as u32, *c as u32));
        }
        for (lo, hi) in ranges {
            intervals.push((*lo as u32, *hi as u32));
        }
        intervals.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::new();
        for (lo, hi) in intervals {
            if let Some((_, last_hi)) = merged.last_mut()
                && lo <= last_hi.saturating_add(1)
            {
                *last_hi = (*last_hi).max(hi);
                continue;
            }
            merged.push((lo, hi));
        }

        let alphabet_max = char::MAX as u32;
        let mut complements = Vec::new();
        let mut next = 0u32;
        for (lo, hi) in merged {
            if lo > next {
                complements.push((next, lo - 1));
            }
            next = next.max(hi.saturating_add(1));
        }
        if next <= alphabet_max {
            complements.push((next, alphabet_max));
        }

        complements
            .into_iter()
            .flat_map(|(lo, hi)| {
                // Rust's char domain excludes the surrogate half-open range.
                // Split complement ranges around it rather than constructing
                // invalid scalar values.
                const SURROGATE_START: u32 = 0xd800;
                const SURROGATE_END: u32 = 0xdfff;
                let mut pieces = Vec::new();
                if lo < SURROGATE_START {
                    pieces.push((lo, hi.min(SURROGATE_START - 1)));
                }
                if hi > SURROGATE_END {
                    pieces.push((lo.max(SURROGATE_END + 1), hi));
                }
                pieces
            })
            .filter_map(|(lo, hi)| {
                let lo = char::from_u32(lo)?;
                let hi = char::from_u32(hi)?;
                Some(range_symbol(lo, hi))
            })
            .collect()
    }

    // Combining neighboring pairs preserves leaf order. Only use this
    // where there are no tag-bearing boundaries within the run.
    fn class_node(&mut self, negate: bool, ranges: &[(char, char)], chars: &[char]) -> usize {
        let position = self.next_position;
        self.next_position += 1;
        let symbols = Self::class_symbols(negate, ranges, chars);
        if symbols.is_empty() {
            // An empty positive class matches no input. A class matcher with
            // no members has exactly that meaning and keeps the position
            // occupied, as TRE's dummy class literal does.
            return self.symbol_at(
                TaggedSymbol::Class {
                    classes: Classes::default(),
                    negate: false,
                    ranges: vec![],
                    chars: vec![],
                },
                position,
            );
        }
        let ids = symbols
            .into_iter()
            .map(|symbol| self.symbol_at(symbol, position))
            .collect();
        balance(ids, |left, right| self.push(TaggedKind::Union(left, right)))
    }

    fn build(&mut self, node: &Node) -> usize {
        match node {
            Node::Char(c) => self.symbol(TaggedSymbol::Char(*c)),
            Node::Any => self.symbol(TaggedSymbol::Any),
            Node::Class {
                negate,
                ranges,
                chars,
                classes,
            } => {
                if *classes == Classes::default() {
                    self.class_node(*negate, ranges, chars)
                } else {
                    // Keep mixed and negated classes as a single predicate.
                    // Materializing the Unicode complement is unnecessary.
                    self.symbol(TaggedSymbol::Class {
                        negate: *negate,
                        classes: *classes,
                        ranges: ranges.clone(),
                        chars: chars.clone(),
                    })
                }
            }
            Node::Backref(_) => unreachable!("backreferences require the capture-aware graph"),
            Node::Anchor(anchor) => {
                self.push(TaggedKind::Literal(TaggedLiteral::Assertion(*anchor as u8)))
            }
            Node::Concat(parts) => {
                if parts.is_empty() {
                    return self.push(TaggedKind::Literal(TaggedLiteral::Empty));
                }
                let mut acc = None;
                for run in crate::regex::atom_runs(parts) {
                    let right = if run.len() == 1 {
                        self.build(&run[0])
                    } else {
                        let ids = run.iter().map(|part| self.build(part)).collect();
                        balance(ids, |left, right| {
                            self.push(TaggedKind::Concat(left, right))
                        })
                    };
                    acc = Some(match acc {
                        None => right,
                        Some(left) => self.push(TaggedKind::Concat(left, right)),
                    });
                }
                acc.expect("nonempty concatenation")
            }
            Node::Alt(branches) => {
                if branches.is_empty() {
                    return self.push(TaggedKind::Literal(TaggedLiteral::Empty));
                }
                let mut branches = branches.iter();
                let mut acc = self.build(branches.next().unwrap());
                for branch in branches {
                    let right = self.build(branch);
                    acc = self.push(TaggedKind::Union(acc, right));
                }
                acc
            }
            Node::Group(inner, group) => {
                let inner = self.build(inner);
                self.attach_submatch(inner, *group)
            }
            Node::Star(inner, greedy) | Node::Plus(inner, greedy) => {
                let arg = self.build(inner);
                let id = self.push(TaggedKind::Iteration {
                    arg,
                    min: usize::from(matches!(node, Node::Plus(..))),
                    max: usize::MAX,
                });
                self.nodes[id].minimal = !greedy;
                id
            }
            Node::Opt(inner, greedy) => {
                let arg = self.build(inner);
                let id = self.push(TaggedKind::Iteration {
                    arg,
                    min: 0,
                    max: 1,
                });
                self.nodes[id].minimal = !greedy;
                id
            }
            Node::Repeat(_, 0, 0, _) => self.push(TaggedKind::Literal(TaggedLiteral::Empty)),
            Node::Repeat(inner, min, max, greedy) => {
                let arg = self.build(inner);
                let id = self.push(TaggedKind::Iteration {
                    arg,
                    min: *min,
                    max: *max,
                });
                self.nodes[id].minimal = !greedy;
                id
            }
        }
    }

    // TRE has no group node. A group mark is attached to the root of the
    // group's own tree; when that root is already marked by a coextensive
    // nested group, an empty left sibling gives the outer mark its own root.
    fn attach_submatch(&mut self, mut root: usize, submatch: usize) -> usize {
        if self.nodes[root].submatch_id.is_some() {
            let empty = self.push(TaggedKind::Literal(TaggedLiteral::Empty));
            root = self.push(TaggedKind::Concat(empty, root));
        }
        self.nodes[root].submatch_id = Some(submatch);
        self.nodes[root].num_submatches += 1;
        root
    }
}

fn collect_group_parents(node: &Node, ancestors: &mut Vec<usize>, out: &mut [Vec<usize>]) {
    match node {
        Node::Group(inner, group) => {
            if *group < out.len() {
                out[*group] = ancestors.clone();
            }
            ancestors.push(*group);
            collect_group_parents(inner, ancestors, out);
            ancestors.pop();
        }
        Node::Repeat(_, 0, 0, _) => {}
        Node::Star(inner, _)
        | Node::Plus(inner, _)
        | Node::Opt(inner, _)
        | Node::Repeat(inner, ..) => {
            collect_group_parents(inner, ancestors, out);
        }
        Node::Concat(nodes) | Node::Alt(nodes) => {
            for child in nodes {
                collect_group_parents(child, ancestors, out);
            }
        }
        _ => {}
    }
}

// First pass of tre_add_tags: count the physical tags in every subtree under
// the boundary context in which it actually occurs. `pending` contains
// submatch boundary events (`id * 2` start, `id * 2 + 1` end).
fn count_tags(nodes: &mut [TaggedNode], node: usize, pending: &mut Vec<usize>) -> usize {
    let (submatch, kind) = (nodes[node].submatch_id, nodes[node].kind.clone());
    if let Some(submatch) = submatch {
        pending.push(submatch * 2);
    }

    let count = match kind {
        TaggedKind::Literal(TaggedLiteral::Symbol { .. }) => {
            if pending.is_empty() {
                0
            } else {
                pending.clear();
                1
            }
        }
        TaggedKind::Literal(_) => 0,
        TaggedKind::Concat(left, right) => {
            count_tags(nodes, left, pending) + count_tags(nodes, right, pending)
        }
        TaggedKind::Union(left, right) => {
            let entry = if pending.is_empty() {
                0
            } else {
                pending.clear();
                1
            };
            // Boundary events from one alternative are invisible in the other,
            // but the residuals merge again after the union.
            let mut left_pending = Vec::new();
            let left_count = count_tags(nodes, left, &mut left_pending);
            let mut right_pending = Vec::new();
            let right_count = count_tags(nodes, right, &mut right_pending);
            pending.extend(left_pending);
            pending.extend(right_pending);
            entry + left_count + right_count + if nodes[node].num_submatches > 0 { 2 } else { 0 }
        }
        TaggedKind::Iteration { arg, .. } => {
            let entry = if pending.is_empty() && !nodes[node].minimal {
                0
            } else {
                pending.clear();
                1
            };
            entry + count_tags(nodes, arg, pending)
        }
    };

    if let Some(submatch) = submatch {
        pending.push(submatch * 2 + 1);
    }
    nodes[node].num_tags = count;
    count
}

struct TagPass {
    minimal_start: Option<usize>,
    minimal_tags: Vec<(usize, usize)>,
    before: Vec<Option<usize>>,
    after: Vec<Option<usize>>,
    directions: Vec<TagDirection>,
    start_tags: Vec<usize>,
    end_tags: Vec<usize>,
    tag: usize,
    next_tag: usize,
    direction: TagDirection,
}

impl TagPass {
    fn new(node_count: usize, num_tags: usize, submatch_count: usize) -> Self {
        Self {
            minimal_start: None,
            minimal_tags: Vec::new(),
            before: vec![None; node_count],
            after: vec![None; node_count],
            directions: vec![TagDirection::Minimize; num_tags],
            start_tags: vec![usize::MAX; submatch_count],
            end_tags: vec![usize::MAX; submatch_count],
            tag: 0,
            next_tag: 1,
            direction: TagDirection::Minimize,
        }
    }

    fn purge(&mut self, pending: &mut Vec<usize>, tag: usize) {
        if let Some(start) = self.minimal_start.take() {
            self.minimal_tags.push((start, tag));
        }
        for event in pending.iter() {
            let submatch = event / 2;
            if submatch < self.start_tags.len() {
                if event % 2 == 0 {
                    self.start_tags[submatch] = tag;
                } else {
                    self.end_tags[submatch] = tag;
                }
            }
        }
        pending.clear();
    }

    fn add_before(&mut self, node: usize, pending: &mut Vec<usize>) {
        let tag = self.tag;
        self.before[node] = Some(tag);
        if tag < self.directions.len() {
            self.directions[tag] = self.direction;
        }
        self.purge(pending, tag);
        self.tag = self.next_tag;
        self.next_tag += 1;
    }
}

// Second pass of tre_add_tags. The unusual tag/next_tag dance in catenation
// is intentional: it is the source of TRE's precedence among concatenation
// boundaries.
fn assign_tags(nodes: &[TaggedNode], node: usize, pending: &mut Vec<usize>, pass: &mut TagPass) {
    let (submatch, kind) = (nodes[node].submatch_id, nodes[node].kind.clone());
    if let Some(submatch) = submatch {
        pending.push(submatch * 2);
    }

    match kind {
        TaggedKind::Literal(TaggedLiteral::Symbol { .. }) => {
            if !pending.is_empty() {
                pass.add_before(node, pending);
            }
        }
        TaggedKind::Literal(_) => {}
        TaggedKind::Concat(left, right) => {
            let after_left_next = pass.next_tag + nodes[left].num_tags;
            let mut reserved = None;
            if nodes[left].num_tags > 0 && nodes[right].num_tags > 0 {
                reserved = Some(pass.next_tag);
                pass.next_tag += 1;
            }
            assign_tags(nodes, left, pending, pass);
            pass.next_tag = after_left_next;
            if let Some(reserved) = reserved {
                pass.tag = reserved;
            }
            assign_tags(nodes, right, pending, pass);
        }
        TaggedKind::Union(left, right) => {
            let (left_tag, right_tag) = if pending.is_empty() {
                (pass.tag, pass.next_tag)
            } else {
                (pass.next_tag, pass.next_tag + 1)
            };
            if !pending.is_empty() {
                pass.add_before(node, pending);
            }
            let has_submatches = nodes[node].num_submatches > 0;
            if has_submatches {
                pass.next_tag += 1;
                pass.tag = pass.next_tag;
                pass.next_tag += 1;
            }

            let mut left_pending = Vec::new();
            assign_tags(nodes, left, &mut left_pending, pass);
            let mut right_pending = Vec::new();
            assign_tags(nodes, right, &mut right_pending, pass);
            pending.extend(left_pending);
            pending.extend(right_pending);

            if has_submatches {
                pass.after[left] = Some(left_tag);
                pass.after[right] = Some(right_tag);
                if left_tag < pass.directions.len() {
                    pass.directions[left_tag] = TagDirection::Maximize;
                }
                if right_tag < pass.directions.len() {
                    pass.directions[right_tag] = TagDirection::Maximize;
                }
            }
            pass.direction = TagDirection::Maximize;
        }
        TaggedKind::Iteration { arg, .. } => {
            let minimal = nodes[node].minimal;
            let enter = pass.tag;
            if minimal {
                pass.direction = TagDirection::Maximize;
            }
            if minimal || !pending.is_empty() {
                pass.add_before(node, pending);
            }
            pass.direction = TagDirection::Minimize;
            assign_tags(nodes, arg, pending, pass);
            if minimal {
                pass.minimal_start = Some(enter);
                pass.direction = TagDirection::Minimize;
            } else {
                pass.direction = TagDirection::Maximize;
            }
        }
    }

    if let Some(submatch) = submatch {
        pending.push(submatch * 2 + 1);
    }
}

fn push_node(nodes: &mut Vec<TaggedNode>, kind: TaggedKind) -> usize {
    let id = nodes.len();
    nodes.push(TaggedNode::new(kind));
    id
}

fn materialize_tags(
    old_nodes: &[TaggedNode],
    node: usize,
    pass: &TagPass,
    nodes: &mut Vec<TaggedNode>,
) -> usize {
    let rebuilt = match old_nodes[node].kind.clone() {
        TaggedKind::Literal(literal) => push_node(nodes, TaggedKind::Literal(literal)),
        TaggedKind::Concat(left, right) => {
            let left = materialize_tags(old_nodes, left, pass, nodes);
            let right = materialize_tags(old_nodes, right, pass, nodes);
            push_node(nodes, TaggedKind::Concat(left, right))
        }
        TaggedKind::Union(left, right) => {
            let left = materialize_tags(old_nodes, left, pass, nodes);
            let right = materialize_tags(old_nodes, right, pass, nodes);
            push_node(nodes, TaggedKind::Union(left, right))
        }
        TaggedKind::Iteration { arg, min, max } => {
            let arg = materialize_tags(old_nodes, arg, pass, nodes);
            push_node(nodes, TaggedKind::Iteration { arg, min, max })
        }
    };

    // If a node has both kinds of wrappers, the after-wrapper is outermost,
    // matching repeated tre_add_tag_left/tre_add_tag_right mutation.
    let mut result = rebuilt;
    if let Some(tag) = pass.before[node] {
        let tag_node = push_node(nodes, TaggedKind::Literal(TaggedLiteral::Tag(tag)));
        result = push_node(nodes, TaggedKind::Concat(tag_node, result));
    }
    if let Some(tag) = pass.after[node] {
        let tag_node = push_node(nodes, TaggedKind::Literal(TaggedLiteral::Tag(tag)));
        result = push_node(nodes, TaggedKind::Concat(result, tag_node));
    }
    result
}

fn count_symbols(nodes: &[TaggedNode], node: usize) -> usize {
    match &nodes[node].kind {
        TaggedKind::Literal(TaggedLiteral::Symbol { .. }) => 1,
        TaggedKind::Literal(_) => 0,
        TaggedKind::Concat(left, right) | TaggedKind::Union(left, right) => {
            count_symbols(nodes, *left) + count_symbols(nodes, *right)
        }
        TaggedKind::Iteration { arg, .. } => count_symbols(nodes, *arg),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyTags {
    Preserve,
    Remove,
    MaximizeFirst,
}

fn copy_ast(
    nodes: &mut Vec<TaggedNode>,
    node: usize,
    position_shift: usize,
    copy_tags: CopyTags,
    directions: &mut [TagDirection],
    first_tag_seen: &mut bool,
) -> usize {
    match nodes[node].kind.clone() {
        TaggedKind::Literal(literal) => {
            let copied = match literal {
                TaggedLiteral::Tag(tag) => match copy_tags {
                    CopyTags::Remove => TaggedLiteral::Empty,
                    CopyTags::MaximizeFirst if !*first_tag_seen => {
                        if tag < directions.len() {
                            directions[tag] = TagDirection::Maximize;
                        }
                        *first_tag_seen = true;
                        TaggedLiteral::Tag(tag)
                    }
                    _ => TaggedLiteral::Tag(tag),
                },
                TaggedLiteral::Symbol { symbol, position } => TaggedLiteral::Symbol {
                    symbol,
                    position: position + position_shift,
                },
                other => other,
            };
            push_node(nodes, TaggedKind::Literal(copied))
        }
        TaggedKind::Concat(left, right) => {
            let left = copy_ast(
                nodes,
                left,
                position_shift,
                copy_tags,
                directions,
                first_tag_seen,
            );
            let right = copy_ast(
                nodes,
                right,
                position_shift,
                copy_tags,
                directions,
                first_tag_seen,
            );
            push_node(nodes, TaggedKind::Concat(left, right))
        }
        TaggedKind::Union(left, right) => {
            let left = copy_ast(
                nodes,
                left,
                position_shift,
                copy_tags,
                directions,
                first_tag_seen,
            );
            let right = copy_ast(
                nodes,
                right,
                position_shift,
                copy_tags,
                directions,
                first_tag_seen,
            );
            push_node(nodes, TaggedKind::Union(left, right))
        }
        TaggedKind::Iteration { arg, min, max } => {
            let arg = copy_ast(
                nodes,
                arg,
                position_shift,
                copy_tags,
                directions,
                first_tag_seen,
            );
            push_node(nodes, TaggedKind::Iteration { arg, min, max })
        }
    }
}

// Exact mutable-position expansion algorithm from TRE. The important and
// very non-obvious rule is that expansion growth inside an unexpanded `*` or
// `+` loop is discarded for siblings inside that loop body: the iteration's
// saved position shift is restored when the loop closes. The growth is still
// accumulated globally and applies after the outermost iteration. This can
// intentionally make positions overlap inside nested repetitions; those
// overlaps are part of TRE's observable capture behavior.
struct ExpandContext {
    pos_add: isize,
    pos_add_total: isize,
    iter_depth: usize,
}

fn copy_counted_node(
    nodes: &mut Vec<TaggedNode>,
    source: usize,
    width: usize,
    flags: CopyTags,
    directions: &mut [TagDirection],
    context: &mut ExpandContext,
) -> usize {
    let shift = usize::try_from(context.pos_add).unwrap_or(0);
    let mut first_tag_seen = false;
    let copy = copy_ast(nodes, source, shift, flags, directions, &mut first_tag_seen);
    context.pos_add += width as isize;
    copy
}

fn expand_visit(
    nodes: &mut Vec<TaggedNode>,
    node: usize,
    directions: &mut [TagDirection],
    context: &mut ExpandContext,
) {
    match nodes[node].kind.clone() {
        TaggedKind::Literal(TaggedLiteral::Symbol { symbol, position }) => {
            let shift = usize::try_from(context.pos_add).unwrap_or(0);
            nodes[node].kind = TaggedKind::Literal(TaggedLiteral::Symbol {
                symbol,
                position: position + shift,
            });
        }
        TaggedKind::Literal(_) => {}
        TaggedKind::Concat(left, right) => {
            expand_visit(nodes, left, directions, context);
            expand_visit(nodes, right, directions, context);
        }
        TaggedKind::Union(left, right) => {
            expand_visit(nodes, left, directions, context);
            expand_visit(nodes, right, directions, context);
        }
        TaggedKind::Iteration { arg, min, max } => {
            let pos_add_last = context.pos_add;
            let expandable = min > 1 || (max != usize::MAX && max > 1);
            if expandable {
                // Copies apply the outer shift themselves. The template is
                // expanded in its own position namespace.
                context.pos_add = 0;
            }
            context.iter_depth += 1;
            expand_visit(nodes, arg, directions, context);

            // TRE restores the saved shift for every iteration, expanded or
            // not. For an unexpanded loop this is exactly what discards
            // nested expansion growth for the remainder of the loop body.
            context.pos_add = pos_add_last;

            if expandable {
                let width = count_symbols(nodes, arg);
                // Generate positions and tags in TRE order, then join the
                // required copies in pairs. Optional copies are ordered
                // alternatives and must retain their original nesting.
                let mut required = Vec::with_capacity(min);
                let mut optional_sequence = None;
                let mut pos_add_save = context.pos_add;

                for copy_index in 0..min {
                    let flags = if copy_index + 1 < min {
                        CopyTags::Remove
                    } else {
                        CopyTags::MaximizeFirst
                    };
                    pos_add_save = context.pos_add;
                    let copy = copy_counted_node(nodes, arg, width, flags, directions, context);
                    required.push(copy);
                }
                let required_sequence = (!required.is_empty()).then(|| {
                    balance(required, |left, right| {
                        push_node(nodes, TaggedKind::Concat(left, right))
                    })
                });

                if max == usize::MAX {
                    pos_add_save = context.pos_add;
                    let copy = copy_counted_node(
                        nodes,
                        arg,
                        width,
                        CopyTags::Preserve,
                        directions,
                        context,
                    );
                    optional_sequence = Some(push_node(
                        nodes,
                        TaggedKind::Iteration {
                            arg: copy,
                            min: 0,
                            max: usize::MAX,
                        },
                    ));
                } else {
                    for _copy_index in min..max {
                        pos_add_save = context.pos_add;
                        let copy = copy_counted_node(
                            nodes,
                            arg,
                            width,
                            CopyTags::Preserve,
                            directions,
                            context,
                        );
                        optional_sequence = Some(match optional_sequence {
                            None => copy,
                            Some(previous) => push_node(nodes, TaggedKind::Concat(copy, previous)),
                        });
                        let empty = push_node(nodes, TaggedKind::Literal(TaggedLiteral::Empty));
                        optional_sequence = Some(push_node(
                            nodes,
                            TaggedKind::Union(empty, optional_sequence.unwrap()),
                        ));
                    }
                }

                context.pos_add = pos_add_save;
                let replacement = match (required_sequence, optional_sequence) {
                    (Some(required), Some(optional)) => {
                        push_node(nodes, TaggedKind::Concat(required, optional))
                    }
                    (Some(required), None) => required,
                    (None, Some(optional)) => optional,
                    (None, None) => push_node(nodes, TaggedKind::Literal(TaggedLiteral::Empty)),
                };
                nodes[node].kind = nodes[replacement].kind.clone();
            }

            context.iter_depth -= 1;
            context.pos_add_total += context.pos_add - pos_add_last;
            if context.iter_depth == 0 {
                context.pos_add = context.pos_add_total;
            }
        }
    }
}

fn expand_counted_iterations(
    nodes: &mut Vec<TaggedNode>,
    root: usize,
    directions: &mut [TagDirection],
) {
    let mut context = ExpandContext {
        pos_add: 0,
        pos_add_total: 0,
        iter_depth: 0,
    };
    expand_visit(nodes, root, directions, &mut context);
}

fn max_reachable_position(nodes: &[TaggedNode], node: usize, maximum: &mut usize) {
    match nodes[node].kind {
        TaggedKind::Literal(TaggedLiteral::Symbol { position, .. }) => {
            *maximum = (*maximum).max(position);
        }
        TaggedKind::Literal(_) => {}
        TaggedKind::Concat(left, right) | TaggedKind::Union(left, right) => {
            max_reachable_position(nodes, left, maximum);
            max_reachable_position(nodes, right, maximum);
        }
        TaggedKind::Iteration { arg, .. } => max_reachable_position(nodes, arg, maximum),
    }
}

fn empty_path_evidence(nodes: &[TaggedNode], node: usize) -> (Vec<usize>, u8) {
    let mut tags = Vec::new();
    let mut assertions = 0u8;

    fn walk(nodes: &[TaggedNode], node: usize, tags: &mut Vec<usize>, assertions: &mut u8) {
        match &nodes[node].kind {
            TaggedKind::Literal(TaggedLiteral::Tag(tag)) => {
                if !tags.contains(tag) {
                    tags.push(*tag);
                }
            }
            TaggedKind::Literal(TaggedLiteral::Assertion(bits)) => *assertions |= bits,
            TaggedKind::Literal(_) => {}
            TaggedKind::Concat(left, right) => {
                walk(nodes, *right, tags, assertions);
                walk(nodes, *left, tags, assertions);
            }
            TaggedKind::Union(left, right) => {
                if nodes[*left].nullable {
                    walk(nodes, *left, tags, assertions);
                } else if nodes[*right].nullable {
                    walk(nodes, *right, tags, assertions);
                }
            }
            TaggedKind::Iteration { arg, .. } => {
                if nodes[*arg].nullable {
                    walk(nodes, *arg, tags, assertions);
                }
            }
        }
    }

    walk(nodes, node, &mut tags, &mut assertions);
    (tags, assertions)
}

fn union_positions(
    first: &[PosAndTags],
    second: &[PosAndTags],
    tags: &[usize],
    assertions: u8,
) -> Vec<PosAndTags> {
    let mut out = Vec::with_capacity(first.len() + second.len());
    for item in first {
        let mut item = item.clone();
        item.tags.extend(tags.iter().copied());
        item.assertions |= assertions;
        out.push(item);
    }
    out.extend(second.iter().cloned());
    out
}

fn compute_nfl(nodes: &mut [TaggedNode], node: usize) {
    match nodes[node].kind.clone() {
        TaggedKind::Literal(TaggedLiteral::Symbol { symbol, position }) => {
            nodes[node].nullable = false;
            nodes[node].firstpos = vec![PosAndTags {
                position,
                symbol,
                tags: Vec::new(),
                assertions: 0,
            }];
            nodes[node].lastpos = nodes[node].firstpos.clone();
        }
        TaggedKind::Literal(_) => {
            nodes[node].nullable = true;
            nodes[node].firstpos = Vec::new();
            nodes[node].lastpos = Vec::new();
        }
        TaggedKind::Concat(left, right) => {
            compute_nfl(nodes, left);
            compute_nfl(nodes, right);
            let nullable = nodes[left].nullable && nodes[right].nullable;
            let first = if nodes[left].nullable {
                let (tags, assertions) = empty_path_evidence(nodes, left);
                union_positions(
                    &nodes[right].firstpos,
                    &nodes[left].firstpos,
                    &tags,
                    assertions,
                )
            } else {
                nodes[left].firstpos.clone()
            };
            let last = if nodes[right].nullable {
                let (tags, assertions) = empty_path_evidence(nodes, right);
                union_positions(
                    &nodes[left].lastpos,
                    &nodes[right].lastpos,
                    &tags,
                    assertions,
                )
            } else {
                nodes[right].lastpos.clone()
            };
            nodes[node].nullable = nullable;
            nodes[node].firstpos = first;
            nodes[node].lastpos = last;
        }
        TaggedKind::Union(left, right) => {
            compute_nfl(nodes, left);
            compute_nfl(nodes, right);
            nodes[node].nullable = nodes[left].nullable || nodes[right].nullable;
            nodes[node].firstpos =
                union_positions(&nodes[left].firstpos, &nodes[right].firstpos, &[], 0);
            nodes[node].lastpos =
                union_positions(&nodes[left].lastpos, &nodes[right].lastpos, &[], 0);
        }
        TaggedKind::Iteration { arg, min, .. } => {
            compute_nfl(nodes, arg);
            nodes[node].nullable = min == 0 || nodes[arg].nullable;
            nodes[node].firstpos = nodes[arg].firstpos.clone();
            nodes[node].lastpos = nodes[arg].lastpos.clone();
        }
    }
}

fn visit_transitions(
    nodes: &[TaggedNode],
    node: usize,
    visit: &mut impl FnMut(&PosAndTags, &PosAndTags),
) {
    let mut connect = |from: &[PosAndTags], to: &[PosAndTags]| {
        for source in from {
            let mut previous = None;
            for dest in to {
                if previous != Some(dest.position) {
                    previous = Some(dest.position);
                    visit(source, dest);
                }
            }
        }
    };
    match nodes[node].kind {
        TaggedKind::Literal(_) => {}
        TaggedKind::Concat(left, right) => {
            connect(&nodes[left].lastpos, &nodes[right].firstpos);
            visit_transitions(nodes, left, visit);
            visit_transitions(nodes, right, visit);
        }
        TaggedKind::Union(left, right) => {
            visit_transitions(nodes, left, visit);
            visit_transitions(nodes, right, visit);
        }
        TaggedKind::Iteration { arg, max, .. } => {
            if max == usize::MAX {
                connect(&nodes[arg].lastpos, &nodes[arg].firstpos);
            }
            visit_transitions(nodes, arg, visit);
        }
    }
}

fn tag_order(directions: &[TagDirection], candidate: &[isize], incumbent: &[isize]) -> bool {
    for (index, direction) in directions.iter().enumerate() {
        let a = candidate.get(index).copied().unwrap_or(-1);
        let b = incumbent.get(index).copied().unwrap_or(-1);
        match direction {
            TagDirection::Minimize => {
                if a < b {
                    return true;
                }
                if a > b {
                    return false;
                }
            }
            TagDirection::Maximize => {
                if a > b {
                    return true;
                }
                if a < b {
                    return false;
                }
            }
        }
    }
    false
}

impl TaggedNfa {
    pub(crate) fn compile(pattern: &Node, group_count: usize) -> Self {
        Self::compile_reserved(pattern, group_count, |_| Ok(()))
            .expect("unmetered compile")
            .0
    }

    pub(crate) fn compile_reserved(
        pattern: &Node,
        group_count: usize,
        admit: impl FnOnce(usize) -> Result<(), crate::eval::EvalError>,
    ) -> Result<(Self, usize), crate::eval::EvalError> {
        let mut builder = TreeBuilder {
            nodes: Vec::new(),
            next_position: 0,
        };
        let mut root = builder.build(pattern);
        root = builder.attach_submatch(root, 0);
        let mut nodes = builder.nodes;

        let mut pending = Vec::new();
        count_tags(&mut nodes, root, &mut pending);
        let num_tags = nodes[root].num_tags;
        let end_tag = num_tags;
        let mut pass = TagPass::new(nodes.len(), num_tags, group_count + 1);
        let mut pending = Vec::new();
        assign_tags(&nodes, root, &mut pending, &mut pass);
        pass.purge(&mut pending, end_tag);

        let mut tagged_nodes = Vec::new();
        root = materialize_tags(&nodes, root, &pass, &mut tagged_nodes);
        let mut nodes = tagged_nodes;

        expand_counted_iterations(&mut nodes, root, &mut pass.directions);

        let mut max_position = 0;
        max_reachable_position(&nodes, root, &mut max_position);
        let final_position = max_position + 1;
        let final_literal = push_node(
            &mut nodes,
            TaggedKind::Literal(TaggedLiteral::Symbol {
                symbol: TaggedSymbol::Final,
                position: final_position,
            }),
        );
        root = push_node(&mut nodes, TaggedKind::Concat(root, final_literal));

        compute_nfl(&mut nodes, root);
        let state_count = final_position + 1;
        // Count destinations first. A transition owns its source symbol
        // (including class ranges) and a union of the two tag lists.
        // Reserve the upper bound for tags, then keep that exact capacity.
        let mut counts = vec![0usize; state_count];
        let mut retained = state_count * size_of::<Vec<NfaTransition>>()
            + pass.directions.capacity() * size_of::<TagDirection>()
            + pass.minimal_tags.capacity() * size_of::<(usize, usize)>()
            + (group_count + 1) * size_of::<SubmatchTags>();
        visit_transitions(&nodes, root, &mut |from, to| {
            counts[from.position] += 1;
            retained = retained.saturating_add(
                size_of::<NfaTransition>()
                    + from.symbol.child_bytes()
                    + (from.tags.len() + to.tags.len()) * size_of::<usize>(),
            );
        });
        let initial = &nodes[root].firstpos;
        for p in initial {
            retained = retained.saturating_add(
                size_of::<PosAndTags>()
                    + p.symbol.child_bytes()
                    + p.tags.len() * size_of::<usize>(),
            );
        }
        let mut parents = vec![Vec::new(); group_count + 1];
        collect_group_parents(pattern, &mut vec![0], &mut parents);
        for chain in &parents {
            retained = retained.saturating_add(chain.len() * size_of::<usize>());
        }
        admit(retained)?;
        let mut transitions: Vec<Vec<NfaTransition>> =
            counts.into_iter().map(Vec::with_capacity).collect();
        visit_transitions(&nodes, root, &mut |source, dest| {
            let mut tags = Vec::with_capacity(source.tags.len() + dest.tags.len());
            tags.extend_from_slice(&source.tags);
            for &tag in &dest.tags {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
            transitions[source.position].push(NfaTransition {
                dest: dest.position,
                symbol: source.symbol.clone(),
                tags,
                assertions: source.assertions | dest.assertions,
            });
        });
        let submatches = (0..=group_count)
            .map(|index| SubmatchTags {
                start: pass.start_tags.get(index).copied().unwrap_or(end_tag),
                end: pass.end_tags.get(index).copied().unwrap_or(end_tag),
                parents: parents.get(index).cloned().unwrap_or_default(),
            })
            .collect();

        Ok((
            Self {
                transitions,
                initial: nodes[root].firstpos.clone(),
                final_state: final_position,
                num_tags,
                end_tag,
                minimal_tags: pass.minimal_tags,
                tag_directions: pass.directions,
                submatches,
            },
            retained,
        ))
    }

    // One entry per state on each of the two alternating frontiers.
    // The destination index is reused after seeding the current frontier.
    // A transition also needs a candidate and the best tags seen so far.
    pub(crate) fn search_workspace(&self) -> usize {
        let tags = self.num_tags.saturating_mul(size_of::<isize>());
        let entry = size_of::<(usize, Vec<isize>)>().saturating_add(tags);
        let per_state = entry.saturating_mul(2).saturating_add(size_of::<usize>());
        let captures = self
            .submatches
            .len()
            .saturating_mul(size_of::<Option<(usize, usize)>>() + size_of::<(isize, isize)>());
        self.transitions
            .len()
            .saturating_mul(per_state)
            .saturating_add(tags.saturating_mul(2))
            .saturating_add(captures)
    }

    pub(crate) fn find(&self, chars: &[char], offset: usize) -> Option<PosixCaptureMatch> {
        let mut pos = offset;
        let states = self.transitions.len();
        let mut reach: Vec<(usize, Vec<isize>)> = Vec::with_capacity(states);
        let mut next_reach: Vec<(usize, Vec<isize>)> = Vec::with_capacity(states);
        let mut state_indices = vec![usize::MAX; states];
        let mut match_end = None;
        let mut match_tags = vec![-1isize; self.num_tags];

        loop {
            if match_end.is_none() {
                for initial in &self.initial {
                    if state_indices[initial.position] != usize::MAX
                        || !Anchor::at(initial.assertions, chars, pos, offset)
                    {
                        continue;
                    }
                    let mut tags = vec![-1isize; self.num_tags];
                    for tag in &initial.tags {
                        if *tag < self.num_tags {
                            tags[*tag] = pos as isize;
                        }
                    }
                    if initial.position == self.final_state {
                        match_end = Some(pos);
                        match_tags.clone_from(&tags);
                    }
                    state_indices[initial.position] = reach.len();
                    reach.push((initial.position, tags));
                }
            } else if reach.is_empty() {
                break;
            }

            if pos >= chars.len() {
                break;
            }

            // Clear even the entries about to be discarded by minimal matching.
            for &(state, _) in &reach {
                state_indices[state] = usize::MAX;
            }

            // tre-match-parallel.c discards states that are still inside
            // a minimal repetition after a new accepting path is found.
            // Paths already in the suffix may continue to a longer match.
            if match_end == Some(pos) && !self.minimal_tags.is_empty() {
                reach.retain(|(_, tags)| {
                    self.minimal_tags.iter().all(|&(start, end)| {
                        start < self.num_tags
                            && end < self.num_tags
                            && (tags[start] != match_tags[start] || tags[end] >= match_tags[end])
                    })
                });
            }
            let input = chars[pos];
            let end_pos = pos + 1;
            for (state, tags) in &reach {
                for transition in &self.transitions[*state] {
                    if !transition.symbol.matches(input)
                        || !Anchor::at(transition.assertions, chars, end_pos, offset)
                    {
                        continue;
                    }

                    let mut candidate = tags.clone();
                    for tag in &transition.tags {
                        if *tag < self.num_tags {
                            candidate[*tag] = end_pos as isize;
                        }
                    }

                    let existing = state_indices[transition.dest];
                    if existing != usize::MAX {
                        if tag_order(&self.tag_directions, &candidate, &next_reach[existing].1) {
                            if transition.dest == self.final_state {
                                match_end = Some(end_pos);
                                match_tags.clone_from(&candidate);
                            }
                            next_reach[existing].1 = candidate;
                        }
                    } else {
                        if transition.dest == self.final_state
                            && (match_end.is_none()
                                || candidate.first().copied().unwrap_or(-1)
                                    <= match_tags.first().copied().unwrap_or(-1))
                        {
                            match_end = Some(end_pos);
                            match_tags.clone_from(&candidate);
                        }
                        state_indices[transition.dest] = next_reach.len();
                        next_reach.push((transition.dest, candidate));
                    }
                }
            }

            reach.clear();
            std::mem::swap(&mut reach, &mut next_reach);
            pos += 1;
        }

        let end = match_end?;
        let mut captures: CaptureSpans = vec![None; self.submatches.len()];
        let mut raw = vec![(-1isize, -1isize); self.submatches.len()];
        for (index, submatch) in self.submatches.iter().enumerate() {
            // TRE eliminates a {0} subtree but retains its capture slots.
            // The absent tags refer to a zero-length span at match start,
            // independently of the enclosing group's final iteration.
            if index != 0 && submatch.start == usize::MAX && submatch.end == usize::MAX {
                let start = raw[0].0;
                raw[index] = (start, start);
                if start >= 0 {
                    captures[index] = Some((start as usize, start as usize));
                }
                continue;
            }
            let start = if submatch.start == self.end_tag {
                end as isize
            } else {
                match_tags.get(submatch.start).copied().unwrap_or(-1)
            };
            let stop = if submatch.end == self.end_tag {
                end as isize
            } else {
                match_tags.get(submatch.end).copied().unwrap_or(-1)
            };
            raw[index] = (start, stop);
            if start >= 0 && stop >= 0 {
                captures[index] = Some((start as usize, stop as usize));
            }
        }

        // Repeated tags can survive into a later iteration in which a nested
        // group did not participate. TRE removes any child capture that is not
        // contained in every parent capture.
        for index in 1..self.submatches.len() {
            for &parent in &self.submatches[index].parents {
                let (child_start, child_end) = raw[index];
                let (parent_start, parent_end) = raw[parent];
                if child_start < parent_start || child_end > parent_end {
                    captures[index] = None;
                    raw[index] = (-1, -1);
                    break;
                }
            }
        }

        let start = captures
            .first()
            .and_then(|span| span.map(|(start, _)| start))
            .unwrap_or(offset);
        Some(PosixCaptureMatch {
            start,
            end,
            captures,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regex::parse_pattern_for_tnfa;

    #[test]
    fn retained_reservation_matches_every_nested_table_capacity() {
        fn storage<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        fn symbol(s: &TaggedSymbol) -> usize {
            match s {
                TaggedSymbol::Class { ranges, chars, .. } => storage(ranges) + storage(chars),
                _ => 0,
            }
        }
        for pattern in [
            "",
            "([a-z]|[0-9])*?",
            "((a|aa)){2,}",
            "(a(b(c)?))*",
            "[^a-z]+(x|y)?",
        ] {
            let (node, groups) = parse_pattern_for_tnfa(pattern);
            let mut admitted = None;
            let (nfa, retained) = TaggedNfa::compile_reserved(&node, groups, |bytes| {
                admitted = Some(bytes);
                Ok(())
            })
            .unwrap();
            let mut bytes = storage(&nfa.transitions)
                + storage(&nfa.initial)
                + storage(&nfa.tag_directions)
                + storage(&nfa.minimal_tags)
                + storage(&nfa.submatches);
            for row in &nfa.transitions {
                bytes += storage(row);
                for edge in row {
                    bytes += symbol(&edge.symbol) + storage(&edge.tags);
                }
            }
            for p in &nfa.initial {
                bytes += symbol(&p.symbol) + storage(&p.tags);
            }
            for s in &nfa.submatches {
                bytes += storage(&s.parents);
            }
            assert_eq!(admitted, Some(bytes), "{pattern}");
            assert_eq!(retained, bytes);
        }
    }

    fn compiled(pattern: &str) -> TaggedNfa {
        let (node, groups) = parse_pattern_for_tnfa(pattern);
        TaggedNfa::compile(&node, groups)
    }

    #[test]
    fn adjacent_alternation_tag_layout() {
        let nfa = compiled("(a|ab)(c|bcd)(d?)");
        assert_eq!(nfa.num_tags, 7);
        assert_eq!(nfa.submatches[0].start, 0);
        assert_eq!(nfa.submatches[0].end, 7);
        assert_eq!(nfa.submatches[1].start, 0);
        assert_eq!(nfa.submatches[1].end, 2);
        assert_eq!(nfa.submatches[2].start, 2);
        assert_eq!(nfa.submatches[2].end, 1);
        assert_eq!(nfa.submatches[3].start, 1);
        assert_eq!(nfa.submatches[3].end, 7);
        assert_eq!(nfa.tag_directions[0], TagDirection::Minimize);
        assert!(
            nfa.tag_directions[1..]
                .iter()
                .all(|direction| *direction == TagDirection::Maximize)
        );
    }

    #[test]
    fn adjacent_alternation_capture_choice() {
        for pattern in ["(a|ab)(c|bcd)(d?)", "(a|ab)(c|bcd)(d?)|abcd"] {
            let nfa = compiled(pattern);
            for (text, start) in [("abcd", 0), ("aabcd", 1), ("aaabcd", 2)] {
                let chars: Vec<char> = text.chars().collect();
                let found = nfa.find(&chars, 0).unwrap();
                assert_eq!(
                    found.captures,
                    vec![
                        Some((start, start + 4)),
                        Some((start, start + 1)),
                        Some((start + 1, start + 4)),
                        Some((start + 4, start + 4)),
                    ]
                );
            }
        }
    }
}
