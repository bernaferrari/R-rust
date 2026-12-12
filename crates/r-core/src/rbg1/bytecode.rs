//! Prove the operand stack of the SWITCH streams in converted GNU v12
//! package records. A compiler-generated call to stop() can be shadowed:
//! its return path reaches the fallback LDNULL with one extra stack item.
//! Explore both states. Never treat that join as a database error.
//!
//! This is an admission check, not authorization to execute arbitrary
//! opcodes. The JIT separately checks the operands of each supported plan.
use super::{Heap, Parsed, T_CHAR, T_INT, T_LANG, T_STR};

// GNU R r90451 src/main/eval.c OP(name, argc), in enum order.
const WIDTHS: [u8; 129] = [
    0, 0, 1, 2, 0, 0, 0, 2, 1, 0, 0, 3, 1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1,
    0, 0, 1, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 2,
    0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 1, 2, 1, 1, 1, 0, 1,
    1, 1, 2, 1, 0, 0, 4, 0, 2, 2, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1, 1, 2, 0, 0, 1, 0,
    0,
];
const SWITCH: usize = 102;
const UNSEEN: u16 = u16::MAX;
const MAX_WORDS: usize = 8192;

type Word = [u8; 4];

fn word(bytes: Word) -> usize {
    u32::from_le_bytes(bytes) as usize
}

#[derive(Clone, Copy, Default, PartialEq)]
struct State {
    // Call markers are strictly increasing operand-stack indices. A
    // bitset represents the complete stack without copying heap vectors.
    calls: u64,
    // Four nested STARTFOR markers, each the nonzero PC of its STEPFOR.
    loops: u64,
    depth: u8,
}

impl State {
    fn marker(self) -> Option<u8> {
        63u8.checked_sub(self.calls.leading_zeros() as u8)
    }
    fn enter(&mut self, at: u8) -> Option<()> {
        if self.marker().is_some_and(|m| m >= at) {
            return None;
        }
        self.calls |= 1u64.checked_shl(at as u32)?;
        Some(())
    }
}

#[derive(Clone, Copy)]
struct Row {
    state: State,
    pc: u16,
    previous: u16,
}

struct Work {
    // 0 means operand; UNSEEN means an opcode with no incoming edges.
    heads: Vec<u16>,
    rows: Vec<Row>,
    remaining: usize,
}

impl Work {
    fn edge(&mut self, target: usize, state: State) -> Option<()> {
        if state.depth > 64 || state.marker().is_some_and(|m| m >= state.depth) {
            return None;
        }
        let max_rows = self.heads.len() * 2;
        let head = self.heads.get_mut(target)?;
        let mut link = *head;
        while link != UNSEEN {
            self.remaining = self.remaining.checked_sub(1)?;
            let row = self.rows.get(link.checked_sub(1)? as usize)?;
            if row.state == state {
                return Some(());
            }
            link = row.previous;
        }
        if self.rows.len() >= max_rows {
            return None;
        }
        self.rows.push(Row {
            state,
            pc: target as u16,
            previous: *head,
        });
        *head = self.rows.len() as u16;
        Some(())
    }
}

// Validate even unreachable dispatch tables. Count the metadata walk
// against the same finite budget as the visited-state chains.
fn tables<'a>(
    words: &[Word],
    pool: &[u32],
    nodes: &'a [Parsed],
    work: &mut Work,
) -> Option<[&'a [Word]; 2]> {
    let index = |i: usize| pool.get(word(words[i])).map(|&r| r as usize);
    let call = nodes.get(index(1)?)?;
    let names = index(2)?;
    let chars = index(3)?;
    let numbers = index(4)?;
    if call.tag != T_LANG {
        return None;
    }
    if names == 0 {
        if chars != 0 {
            return None;
        }
    } else {
        let names = nodes.get(names)?;
        if names.tag != T_STR || names.len == 0 || names.len != nodes.get(chars)?.len {
            return None;
        }
        work.remaining = work.remaining.checked_sub(names.len as usize)?;
        for &id in names.refs.get(1..)? {
            if nodes.get(id as usize)?.tag != T_CHAR {
                return None;
            }
        }
    }
    let mut offsets = |id: usize| {
        let table = nodes.get(id)?;
        if table.tag != T_INT || table.len == 0 {
            return None;
        }
        let (destinations, remainder) = table.data.as_chunks::<4>();
        if !remainder.is_empty() || destinations.len() != table.len as usize {
            return None;
        }
        work.remaining = work.remaining.checked_sub(destinations.len())?;
        for &dest in destinations {
            if *work.heads.get(word(dest))? == 0 {
                return None;
            }
        }
        Some(destinations)
    };
    Some([
        if chars == 0 { &[] } else { offsets(chars)? },
        offsets(numbers)?,
    ])
}

pub(super) fn prove(heap: &mut Heap, code: &[u8], pool: &[u32], nodes: &[Parsed]) -> Option<()> {
    let (words, tail) = code.as_chunks::<4>();
    if !tail.is_empty() || words.len() < 2 {
        return None;
    }
    let mut pc = 1;
    let mut has_switch = false;
    while pc < words.len() {
        let opcode = word(words[pc]);
        has_switch |= opcode == SWITCH;
        pc += 1 + *WIDTHS.get(opcode)? as usize;
    }
    if pc != words.len() {
        return None;
    }
    if !has_switch {
        return Some(());
    }
    let n = words.len();
    if n > MAX_WORDS {
        return None;
    }
    let _ticket = heap
        .reserve_workspace(n * (size_of::<u16>() + 2 * size_of::<Row>()))
        .ok()?;
    let mut work = Work {
        heads: Vec::new(),
        rows: Vec::new(),
        remaining: 65_536,
    };
    work.heads.try_reserve_exact(n).ok()?;
    work.heads.resize(n, 0);
    work.rows.try_reserve_exact(2 * n).ok()?;
    pc = 1;
    while pc < n {
        work.heads[pc] = UNSEEN;
        pc += 1 + WIDTHS[word(words[pc])] as usize;
    }
    pc = 1;
    while pc < n {
        let op = word(words[pc]);
        if op == SWITCH {
            tables(&words[pc..], pool, nodes, &mut work)?;
        }
        pc += 1 + WIDTHS[op] as usize;
    }
    work.edge(1, State::default())?;
    let mut returned = false;
    let mut cursor = 0;
    while let Some(&row) = work.rows.get(cursor) {
        cursor += 1;
        let mut s = row.state;
        let pc = usize::from(row.pc);
        let op = word(words[pc]);
        let mut next = pc + 1 + WIDTHS[op] as usize;
        let arg = |i: usize| word(words[pc + i]);
        match op {
            // RETURN pops the result. A shadowed synthetic call can
            // leave a value below it that dies with this activation.
            1 | 103
                if s.calls == 0
                    && s.depth > (u64::BITS - s.loops.leading_zeros()).div_ceil(16) as u8 =>
            {
                returned = true;
                continue;
            }
            2 => next = arg(1), // GOTO
            3 => {
                // BRIFNOT
                s.depth = s.depth.checked_sub(1)?;
                work.edge(arg(2), s)?;
            }
            4 | 6 => s.depth = s.depth.checked_sub(1)?,
            5 if s.depth > 0 => s.depth += 1,
            7 => work.edge(arg(2), s)?, // STARTLOOPCNTXT
            8 => {}
            11 if s.depth > 0 && s.loops >> 48 == 0 => {
                next = arg(3);
                // A protected for loop jumps to STARTLOOPCNTXT 1;
                // GOTO STEPFOR instead of entering STEPFOR directly.
                let step = if word(*words.get(next)?) == 7 {
                    if word(*words.get(next + 1)?) != 1 || word(*words.get(next + 3)?) != 2 {
                        return None;
                    }
                    word(*words.get(next + 4)?)
                } else {
                    next
                };
                if word(*words.get(step)?) != 12 || work.heads[step] == 0 {
                    return None;
                }
                s.loops = (s.loops << 16) | step as u64;
            }
            12 if s.loops as u16 == row.pc => work.edge(arg(1), s)?,
            13 if s.loops != 0 => s.loops >>= 16,
            15 | 94 => {} // visibility
            16..=21 | 40 | 41 | 92 | 93 => s.depth += 1,
            22 | 42 | 43 | 49 | 50 | 59 | 73 | 75..=83 | 95 | 116 | 118 | 121 | 122
                if s.depth > 0 => {}
            23..=27 => {
                // GETFUN family
                s.enter(s.depth)?;
                s.depth += 1;
            }
            28 => s.enter(s.depth.checked_sub(1)?)?, // CHECKFUN
            29 | 30 | 34..=37 if s.calls != 0 => s.depth += 1,
            31 | 33 if s.depth > s.marker()? + 1 => {}
            32 if s.calls != 0 => {}
            38 | 39 | 98 | 99 => {
                let marker = s.marker()?;
                if op >= 98 && marker < 2 {
                    return None;
                }
                s.calls &= !(1 << marker);
                s.depth = if op == 98 { marker - 1 } else { marker + 1 };
            }
            44..=48 | 51..=58 | 74 | 84 | 89 | 91 | 106 | 117 | 120 if s.depth >= 2 => s.depth -= 1,
            61 | 96 if s.depth > 0 => s.depth += 3,
            62 | 85 | 86 | 97 | 107 | 108 if s.depth >= 3 => s.depth -= 2,
            63 | 65 | 69 | 71 => {
                let assign = matches!(op, 65 | 71);
                let marker = s.depth.checked_sub(1 + u8::from(assign))?;
                work.edge(
                    arg(2),
                    State {
                        depth: marker + 1,
                        ..s
                    },
                )?;
                s.enter(marker)?;
            }
            64 | 66 | 70 | 72 => {
                let marker = s.marker()?;
                if matches!(op, 66 | 72) && s.depth <= marker + 1 {
                    return None;
                }
                s.calls &= !(1 << marker);
                s.depth = marker + 1;
            }
            87 | 109 if s.depth >= 4 => s.depth -= 3,
            88 | 90 | 104 | 110 if s.depth > 0 => work.edge(arg(2), s)?,
            100 if s.depth >= 2 => {}
            101 if s.depth >= 2 => s.depth += 1,
            SWITCH => {
                s.depth = s.depth.checked_sub(1)?;
                // Character and numeric dispatch can have distinct tables.
                for table in tables(&words[pc..], pool, nodes, &mut work)? {
                    for &dest in table {
                        work.edge(word(dest), s)?;
                    }
                }
                continue;
            }
            105 | 111 if s.depth >= 2 => work.edge(
                arg(2),
                State {
                    depth: s.depth - 1,
                    ..s
                },
            )?,
            112..=115 | 119 => {
                let rank = u8::try_from(arg(2)).ok()?;
                let remove = rank.checked_add(u8::from(matches!(op, 114 | 115)))?;
                if s.depth <= remove {
                    return None;
                }
                s.depth -= remove;
            }
            123 => work.edge(
                arg(2),
                State {
                    depth: s.depth + 1,
                    ..s
                },
            )?,
            124 if s.depth > 0 => {}
            125 | 126 if s.depth >= 2 => {}
            127 => s.depth += 1,
            128 if s.depth >= 2 => s.depth -= 1,
            _ => return None, // unproven: keep the existing source fallback
        }
        work.edge(next, s)?;
    }
    returned.then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(words: &[i32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn check(heap: &mut Heap, words: &[i32], targets: &[i32]) -> bool {
        let table = || Parsed {
            tag: T_INT,
            len: targets.len() as u32,
            data: bytes(targets),
            refs: vec![0],
            meta: 0,
        };
        let call = Parsed {
            tag: T_LANG,
            ..table()
        };
        prove(heap, &bytes(words), &[2, 1, 0], &[table(), table(), call]).is_some()
    }

    #[test]
    fn shadowable_switch_call_merges_without_assuming_stop_never_returns() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let mut code = [12, 20, 1, 102, 0, 2, 2, 1, 23, 4, 34, 6, 38, 5, 17, 1];
        let targets = [8, 14];
        assert!(check(&mut heap, &code, &targets));
        assert_eq!(heap.payload_bytes(), base);
        assert!(!check(&mut heap, &code, &[8, 13])); // operand
        assert!(!check(&mut heap, &code, &[8, 16])); // end
        assert!(!check(&mut heap, &code, &[8, 10])); // argument without GETFUN
        let mut malformed = code;
        malformed[5] = 1; // names point at an integer offsets vector
        assert!(!check(&mut heap, &malformed, &targets));
        malformed = code;
        malformed[6] = 1; // offsets without a name vector
        assert!(!check(&mut heap, &malformed, &targets));
        malformed = code;
        malformed[4] = i32::MAX; // missing switch call
        assert!(!check(&mut heap, &malformed, &targets));
        heap.limits.memory_cap_bytes = Some(base);
        assert!(!check(&mut heap, &code, &targets));
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = None;
        assert!(check(&mut heap, &code, &targets));
        code[14] = 4; // POP underflows only on the direct no-match edge.
        assert!(!check(&mut heap, &code, &targets));
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn stack_growing_cycle_is_unproven_even_when_another_branch_returns() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        assert!(!check(
            &mut heap,
            &[12, 20, 1, 102, 0, 2, 2, 1, 17, 2, 8, 17, 1],
            &[8, 11]
        ));
        assert_eq!(heap.payload_bytes(), base);
    }
}
