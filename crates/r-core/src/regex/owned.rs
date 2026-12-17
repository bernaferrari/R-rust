//! Session-owned POSIX patterns. Unlike the low-level matcher, these are
//! fully compiled before a subject is examined, so allocation failures
//! cannot be confused with a search that found no match.
use super::{
    CaptureSearchOverflow, Node, PosixCaptureMatch, PosixPattern, needs_repetition_tags, parse_tree,
};
use crate::{
    eval::EvalError,
    heap::{Heap, WorkspaceCharge},
    regex_tnfa::{TaggedNfa, workspace_bytes},
};

pub struct SessionPattern {
    compiled: Box<PosixPattern>,
    // Dropping a compiled pattern must not depend on the current heap.
    _syntax: WorkspaceCharge,
    _tables: Option<WorkspaceCharge>,
}

fn tree_bytes(node: &Node) -> usize {
    match node {
        Node::Class { ranges, chars, .. } => {
            ranges.capacity() * size_of::<(char, char)>() + chars.capacity() * size_of::<char>()
        }
        Node::Star(inner, _)
        | Node::Plus(inner, _)
        | Node::Opt(inner, _)
        | Node::Group(inner, _)
        | Node::Repeat(inner, ..) => size_of::<Node>() + tree_bytes(inner),
        Node::Alt(parts) | Node::Concat(parts) => {
            parts.capacity() * size_of::<Node>() + parts.iter().map(tree_bytes).sum::<usize>()
        }
        _ => 0,
    }
}

// The parser's wide input, class intervals and geometric vector growth
// overlap. Include up to four nodes per scalar for concatenations, boxes
// and the two branches of a case-insensitive backreference literal.
pub(super) fn syntax_bytes(count: usize) -> usize {
    count.saturating_mul(4 * size_of::<Node>() + 4 * size_of::<(char, char)>() + size_of::<char>())
}

impl SessionPattern {
    /// Diagnostic validation also decodes a wide pattern and can build a
    /// temporary tree for tagged workspace sizing. Keep admission failures
    /// distinct from syntax errors so callers never warn and continue.
    pub fn validate(
        heap: &mut Heap,
        pattern: &str,
    ) -> Result<Result<bool, super::PosixRegexError>, EvalError> {
        let len = pattern.chars().count();
        let bytes = if pattern.contains(['(', '*', '+', '?', '{']) {
            syntax_bytes(len)
        } else {
            len.saturating_mul(size_of::<char>())
        };
        let _validation = heap.reserve_workspace(bytes)?;
        Ok(super::validate_posix_for_positions(pattern))
    }

    pub fn supports_captures(heap: &mut Heap, pattern: &str) -> Result<bool, EvalError> {
        let _scan =
            heap.reserve_workspace(pattern.chars().count().saturating_mul(size_of::<char>()))?;
        Ok(super::capture_engine_supports(pattern))
    }

    pub fn search(heap: &mut Heap, pattern: &str) -> Result<Self, EvalError> {
        Self::search_with_case(heap, pattern, false)
    }

    pub fn captures(heap: &mut Heap, pattern: &str) -> Result<Self, EvalError> {
        Self::captures_with_case(heap, pattern, false)
    }

    pub fn search_with_case(
        heap: &mut Heap,
        pattern: &str,
        ignore_case: bool,
    ) -> Result<Self, EvalError> {
        Self::compile(heap, pattern, false, ignore_case, None)
    }

    pub fn captures_with_case(
        heap: &mut Heap,
        pattern: &str,
        ignore_case: bool,
    ) -> Result<Self, EvalError> {
        Self::compile(heap, pattern, true, ignore_case, None)
    }

    pub fn positions(
        heap: &mut Heap,
        pattern: &str,
        ignore_case: bool,
        wide: bool,
    ) -> Result<Self, EvalError> {
        Self::compile(
            heap,
            pattern,
            false,
            ignore_case,
            wide.then_some(ignore_case),
        )
    }

    fn compile(
        heap: &mut Heap,
        pattern: &str,
        captures: bool,
        ignore_case: bool,
        wide_named_case: Option<bool>,
    ) -> Result<Self, EvalError> {
        let descriptor = size_of::<PosixPattern>();
        let budget = syntax_bytes(pattern.chars().count()).saturating_add(descriptor);
        let mut syntax = heap.reserve_workspace(budget)?;
        let single_byte = heap.io.native_encoding != crate::locale::NativeEncoding::Utf8;
        let (node, group_count) =
            parse_tree(pattern, ignore_case, single_byte, wide_named_case, false);
        let tagged_search = needs_repetition_tags(&node, false);
        let mut compiled = Box::new(PosixPattern {
            node,
            group_count,
            tagged_search,
            tnfa: std::sync::OnceLock::new(),
        });
        syntax.resize(heap, descriptor + tree_bytes(&compiled.node))?;
        let mut tables = None;
        if tagged_search || captures {
            let nfa = if let Some(work) = workspace_bytes(&compiled.node) {
                let mut storage = heap.reserve_workspace(work)?;
                let (nfa, retained) =
                    TaggedNfa::compile_reserved(&compiled.node, group_count, |bytes| {
                        if bytes > work {
                            storage.resize(heap, bytes)?;
                        }
                        Ok(())
                    })?;
                // Admit a reusable search frontier before publishing the
                // pattern. A denial must not be interpreted as no match.
                storage.resize(heap, retained.saturating_add(nfa.search_workspace()))?;
                tables = Some(storage);
                Some(nfa)
            } else if tagged_search {
                return Err(EvalError::TypeError("regular expression is too complex"));
            } else {
                // regexec can fall back for syntax unsupported by the capture engine.
                None
            };
            compiled.tnfa = std::sync::OnceLock::from(nfa);
        }
        Ok(Self {
            compiled,
            _syntax: syntax,
            _tables: tables,
        })
    }

    pub fn find(&self, chars: &[char], offset: usize) -> Option<(usize, usize)> {
        self.compiled.find(chars, offset)
    }

    pub fn find_captures(
        &self,
        chars: &[char],
        offset: usize,
    ) -> Result<Option<PosixCaptureMatch>, CaptureSearchOverflow> {
        // Never initialize an uncharged automaton via the low-level OnceLock.
        let nfa = self
            .compiled
            .tnfa
            .get()
            .and_then(Option::as_ref)
            .ok_or(CaptureSearchOverflow)?;
        Ok(nfa.find(chars, offset))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontier_and_tags_are_charged_alongside_retained_tables() {
        let pattern = "((a|ab)+)(b)?";
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        let p = SessionPattern::captures(&mut heap, pattern).unwrap();
        let compiled = &p.compiled;
        let (nfa, retained) =
            TaggedNfa::compile_reserved(&compiled.node, compiled.group_count, |_| Ok(())).unwrap();
        let workspace = nfa.search_workspace();
        let tree = size_of::<PosixPattern>() + tree_bytes(&compiled.node);
        let total = baseline + tree + retained + workspace;
        assert_eq!(heap.payload_bytes(), total);
        let cap = total + 1;
        heap.limits.memory_cap_bytes = Some(cap);
        assert!(heap.reserve_workspace(2).is_err());
        for _ in 0..3 {
            let found = p
                .find_captures(&['x', 'a', 'b', 'a', 'b'], 1)
                .unwrap()
                .unwrap();
            assert_eq!(found.captures[0], Some((1, 5)));
        }
        drop(p);
        assert_eq!(heap.payload_bytes(), baseline);
        let charge = heap.reserve_workspace(2).unwrap();
        drop(charge);
        assert_eq!(heap.limits.memory_cap_bytes, Some(cap));
    }

    #[test]
    fn greedy_scalar_repetition_backtracks_at_scalar_boundaries() {
        let mut heap = Heap::new();
        let p = SessionPattern::search(&mut heap, "é{2,4}é!").unwrap();
        assert!(!p.compiled.tagged_search);
        assert_eq!(p.find(&['é', 'é', 'é', '!'], 0), Some((0, 4)));
        assert_eq!(p.find(&['é', 'é', '!'], 0), None);
        assert_eq!(
            p.find(&['x', 'é', 'é', 'é', 'é', 'é', '!'], 1),
            Some((1, 7))
        );
    }

    #[test]
    fn compilation_denial_drops_earlier_reservations_and_can_retry() {
        let pattern = "((ab|[c-e]){1,3})+";
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + pattern.chars().count() * size_of::<u32>());
        assert!(matches!(
            SessionPattern::search(&mut heap, pattern),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), base);
        // Let parsing succeed and reject only the tagged compiler.
        let (node, _) = super::super::parse_pattern(pattern);
        let work = workspace_bytes(&node).unwrap();
        heap.limits.memory_cap_bytes = Some(base + work);
        assert!(SessionPattern::captures(&mut heap, pattern).is_err());
        assert_eq!(heap.payload_bytes(), base);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = None;
        let p = SessionPattern::captures(&mut heap, pattern).unwrap();
        assert!(p.find_captures(&['a', 'b', 'd'], 0).unwrap().is_some());
        drop(p);
        assert_eq!(heap.payload_bytes(), base);
        assert!(SessionPattern::search(&mut heap, "((a{255}){255})+").is_err());
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn retained_tables_follow_the_original_arena_across_swaps_gc_and_drop() {
        use crate::{
            gc::{self, RootSet},
            roots::{RootStack, RootTable},
        };
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        let mut p = SessionPattern::captures(&mut heap, "((a|[c-z])b)*?").unwrap();
        let bytes = heap.payload_bytes() - baseline;
        let tree = size_of::<PosixPattern>() + tree_bytes(&p.compiled.node);
        assert!(bytes > tree);
        let mut original = std::mem::take(&mut heap);
        gc::collect(
            &mut original,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        assert_eq!(original.payload_bytes(), baseline + bytes);
        let second = heap.payload_bytes();
        p = SessionPattern::search(&mut heap, "abc").unwrap();
        assert_eq!(original.payload_bytes(), baseline);
        assert_eq!(
            heap.payload_bytes(),
            second + size_of::<PosixPattern>() + tree_bytes(&p.compiled.node)
        );
        assert_eq!(p.find(&['a', 'b', 'c'], 0), Some((0, 3)));
        drop(p);
        assert_eq!(heap.payload_bytes(), second);
        let detached = SessionPattern::captures(&mut heap, "(x)").unwrap();
        drop(heap);
        drop(detached);
        assert_eq!(original.payload_bytes(), baseline);
    }

    #[test]
    fn simultaneous_patterns_share_the_original_limit_and_release_for_retry() {
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        let cap = baseline + 256 * 1024;
        heap.limits.memory_cap_bytes = Some(cap);
        let pattern = "abcdefghijklmnopqrstuvwxyz";
        let mut held = Vec::new();
        for _ in 0..256 {
            match SessionPattern::captures(&mut heap, pattern) {
                Ok(p) => held.push(p),
                Err(EvalError::TypeError("memory limit exceeded")) => break,
                Err(e) => panic!("unexpected compile error: {e:?}"),
            }
        }
        assert!(!held.is_empty() && held.len() < 256);
        assert!(heap.payload_bytes() <= cap);
        let bytes = heap.payload_bytes();
        assert!(SessionPattern::captures(&mut heap, pattern).is_err());
        assert_eq!(heap.payload_bytes(), bytes);
        drop(held.pop());
        held.push(SessionPattern::captures(&mut heap, pattern).unwrap());
        assert_eq!(heap.payload_bytes(), bytes);
        drop(held);
        assert_eq!(heap.payload_bytes(), baseline);
    }
}
