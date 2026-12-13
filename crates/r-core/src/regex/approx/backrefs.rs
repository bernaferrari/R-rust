//! TRE switches to capture-aware backtracking when a pattern references
//! a group. Keep a bounded explicit choice stack, so even nullable loops
//! never recurse on the host stack. A successful branch does not commit
//! until every alternative at that same start has been considered.

use super::{Layout, MAX_PROGRAM, MAX_WORK, Node, Program, State, accepts, class_size};
use crate::{
    eval::EvalError,
    heap::{Heap, WorkspaceCharge},
    regex::{Anchor, parse_tree},
};

const MAX_CHOICES: usize = 16_384;
const LIMIT: &str = "regular expression is too complex";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Path {
    pc: usize,
    pos: usize,
    // TRE references use exactly one digit; an unmatched group is empty.
    groups: [(usize, usize); 9],
}

struct Choice {
    path: Path,
    tried_body: bool,
}

pub struct BackrefPattern {
    program: Program,
    start: usize,
    choices: Vec<Choice>,
    initial: Vec<Path>,
    initial_charge: WorkspaceCharge,
    seen_empty: Vec<usize>,
    remaining: usize,
    _program_charge: WorkspaceCharge,
    stack_charge: WorkspaceCharge,
}

fn spend(heap: &Heap, remaining: &mut usize, cost: usize) -> Result<(), EvalError> {
    let before = *remaining;
    *remaining = before
        .checked_sub(cost)
        .ok_or(EvalError::TypeError(LIMIT))?;
    if before / 512 != *remaining / 512 {
        heap.check_numerical_limits()?;
    }
    Ok(())
}

fn push_path<T>(
    heap: &mut Heap,
    stack: &mut Vec<T>,
    charge: &mut WorkspaceCharge,
    value: T,
) -> Result<(), EvalError> {
    let len = stack.len();
    if len >= MAX_CHOICES {
        return Err(EvalError::TypeError(LIMIT));
    }
    if len == stack.capacity() {
        let cap = (len * 2).max(8);
        charge.resize(heap, cap * size_of::<T>())?;
        stack
            .try_reserve_exact(cap - len)
            .map_err(|_| EvalError::TypeError(LIMIT))?;
    }
    stack.push(value);
    Ok(())
}

impl BackrefPattern {
    pub fn new(
        heap: &mut Heap,
        pattern: &str,
        ignore_case: bool,
        wide: bool,
    ) -> Result<Self, EvalError> {
        let len = pattern.chars().take(MAX_PROGRAM + 1).count();
        if len > MAX_PROGRAM {
            return Err(EvalError::TypeError(LIMIT));
        }
        let _syntax = heap.reserve_workspace(
            len * (4 * size_of::<Node>() + 4 * size_of::<(char, char)>() + size_of::<char>()),
        )?;
        let single_byte = heap.io.native_encoding != crate::locale::NativeEncoding::Utf8;
        let (tree, _) = parse_tree(
            pattern,
            ignore_case,
            single_byte,
            wide.then_some(ignore_case),
            true,
        );
        let layout = Layout::plan(&tree, true);
        if layout.states > MAX_PROGRAM || layout.classes > MAX_PROGRAM {
            return Err(EvalError::TypeError(LIMIT));
        }
        let count = layout.states + 1;
        let charge = heap.reserve_workspace(
            count * (size_of::<State>() + size_of::<usize>())
                + layout.classes * size_of::<(char, char)>(),
        )?;
        let mut program = Program {
            captures: true,
            ..Program::default()
        };
        program
            .states
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError(LIMIT))?;
        let accept = program
            .push(State::Accept)
            .map_err(|_| EvalError::TypeError(LIMIT))?;
        let start = program
            .compile(&tree, accept)
            .map_err(|_| EvalError::TypeError(LIMIT))?;
        debug_assert_eq!(program.states.len(), count);
        let mut seen_empty = Vec::new();
        seen_empty
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError(LIMIT))?;
        seen_empty.resize(count, 0);
        Ok(Self {
            seen_empty,
            program,
            start,
            choices: vec![],
            initial: vec![],
            initial_charge: heap.reserve_workspace(0)?,
            remaining: MAX_WORK,
            _program_charge: charge,
            stack_charge: heap.reserve_workspace(0)?,
        })
    }

    pub fn find(
        &mut self,
        heap: &mut Heap,
        chars: &[char],
        offset: usize,
    ) -> Result<Option<(usize, usize)>, EvalError> {
        heap.check_numerical_limits()?;
        self.choices.clear();
        for begin in offset..=chars.len() {
            // Every start spends at least one step. The descending work
            // counter therefore doubles as a unique, nonzero generation
            // for TRE's empty-reference guard without clearing every state.
            let generation = self.remaining;
            let mut best = None;
            self.initial.clear();
            let mut collecting = true;
            let mut path = Path {
                pc: self.start,
                pos: begin,
                ..Path::default()
            };
            loop {
                spend(heap, &mut self.remaining, 1)?;
                let next = match &self.program.states[path.pc] {
                    // tre-match-backtrack.c enters the first viable
                    // initial state immediately and stacks all subsequent
                    // states in order. This changes which failure owns
                    // the end-of-subject retry test.
                    State::Accept | State::Consume(..) | State::Backref(..) if collecting => {
                        // TRE emits upper and lower initial entries with
                        // the same position ID. Both enter the same state
                        // and can consume either spelling. Preserve the
                        // entry order without duplicating the graph.
                        if matches!(&self.program.states[path.pc],
                            State::Consume(Node::Class { classes, .. }, _) if classes.folded_literal)
                        {
                            push_path(heap, &mut self.initial, &mut self.initial_charge, path)?;
                        }
                        push_path(heap, &mut self.initial, &mut self.initial_charge, path)?;
                        None
                    }
                    State::Accept => {
                        best = Some(best.map_or(path.pos, |end: usize| end.max(path.pos)));
                        None
                    }
                    State::Assert(anchor, to) => {
                        Anchor::at(*anchor as u8, chars, path.pos, offset).then_some(*to)
                    }
                    State::Consume(atom, to) => {
                        spend(heap, &mut self.remaining, class_size(atom))?;
                        // TRE advances before testing a transition. Its final
                        // failure position determines whether it can restart.
                        chars.get(path.pos).and_then(|&ch| {
                            path.pos += 1;
                            accepts(atom, ch, false).then_some(*to)
                        })
                    }
                    State::Open(group, to) => {
                        path.groups[*group] = (path.pos, path.pos);
                        Some(*to)
                    }
                    State::Close(group, to) => {
                        path.groups[*group].1 = path.pos;
                        Some(*to)
                    }
                    State::Backref(group, to) => {
                        let (a, b) = path.groups[*group];
                        let width = b - a;
                        // Even with REG_ICASE, GNU TRE compares captured
                        // text exactly. Compare in chunks for interruption.
                        let mut same = width <= chars.len() - path.pos;
                        if same {
                            for (left, right) in chars[a..b]
                                .chunks(512)
                                .zip(chars[path.pos..path.pos + width].chunks(512))
                            {
                                spend(heap, &mut self.remaining, left.len())?;
                                if left != right {
                                    same = false;
                                    break;
                                }
                            }
                        }
                        // tre-match-backtrack.c tracks empty matches by
                        // destination across alternatives, not just one path.
                        if same && (width != 0 || self.seen_empty[*to] != generation) {
                            self.seen_empty[*to] = if width == 0 { generation } else { 0 };
                            path.pos += width;
                            Some(*to)
                        } else {
                            None
                        }
                    }
                    State::Split(_, right) => {
                        // Choice offsets are monotonic. Revisiting the same
                        // split without consuming input is a nullable loop.
                        let mut cycle = false;
                        for prior in self
                            .choices
                            .iter()
                            .rev()
                            .take_while(|p| p.path.pos == path.pos)
                        {
                            spend(heap, &mut self.remaining, 1)?;
                            if prior.tried_body && prior.path.pc == path.pc {
                                cycle = true;
                                break;
                            }
                        }
                        if cycle {
                            None
                        } else {
                            // TRE explores the continuation before extending
                            // a repetition. Keep the frame through both arms
                            // to detect cycles even while executing the body.
                            push_path(
                                heap,
                                &mut self.choices,
                                &mut self.stack_charge,
                                Choice {
                                    path,
                                    tried_body: false,
                                },
                            )?;
                            Some(*right)
                        }
                    }
                };
                if let Some(pc) = next {
                    path.pc = pc;
                    continue;
                }
                while self.choices.last().is_some_and(|c| c.tried_body) {
                    spend(heap, &mut self.remaining, 1)?;
                    self.choices.pop();
                }
                let Some(saved) = self.choices.last_mut() else {
                    if collecting && !self.initial.is_empty() {
                        self.initial.rotate_left(1);
                        collecting = false;
                    }
                    if let Some(initial) = self.initial.pop() {
                        path = initial;
                        continue;
                    }
                    break;
                };
                saved.tried_body = true;
                let State::Split(left, _) = self.program.states[saved.path.pc] else {
                    unreachable!("only splits push choices")
                };
                path = Path {
                    pc: left,
                    ..saved.path
                };
            }
            if let Some(end) = best {
                return Ok(Some((begin, end)));
            }
            // GNU's retry test examines the last exhausted branch, not
            // the offset at which this attempt began.
            if path.pos == chars.len() {
                break;
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_is_an_error_and_releases_memory() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let mut re = BackrefPattern::new(&mut heap, r"(a|aa)\1", false, false).unwrap();
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes());
        assert!(re.find(&mut heap, &['a'; 4], 0).is_err());
        heap.limits.memory_cap_bytes = None;
        assert_eq!(re.find(&mut heap, &['a'; 4], 0).unwrap(), Some((0, 4)));
        re.remaining = 1;
        assert!(re.find(&mut heap, &['a'; 4], 0).is_err());
        drop(re);
        assert_eq!(heap.payload_bytes(), base);
    }
}
