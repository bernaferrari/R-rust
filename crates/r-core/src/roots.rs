#![forbid(unsafe_code)]
//! Unified rooting: scoped evaluation roots and stable host handles.

use crate::id::ValueId;
use smallvec::SmallVec;

/// A scoped stack of root frames for evaluator temporaries.
///
/// Frames close in strict LIFO order through RAII guards; every handle
/// inside a live frame is traced as a GC root. Interior mutability lets the
/// collector read the root set while frames are open — which is exactly when
/// collection happens — while frame guards enforce scoping: dropping a
/// frame that is not innermost panics, because that is always an evaluator
/// bug. This replaces the manual `PROTECT`/`UNPROTECT` protocol.
#[derive(Debug, Default, Clone)]
pub struct RootStack {
    frames: std::rc::Rc<std::cell::RefCell<Frames>>,
}

#[derive(Debug, Default)]
struct Frames {
    slots: Vec<SmallVec<[ValueId; 8]>>,
    depth: usize,
}

impl RootStack {
    pub fn new() -> RootStack {
        RootStack::default()
    }

    /// Open a new root frame. The frame closes when the returned guard drops.
    /// The guard owns a clone of the stack handle rather than borrowing it:
    /// evaluation can keep the frame open across `&mut Heap` reborrows, which
    /// is exactly the shape mid-evaluation collection needs under safe Rust.
    #[inline]
    pub fn frame(&self) -> RootFrame {
        let mut frames = self.frames.borrow_mut();
        // Reuse storage at each nesting depth. An evaluation typically
        // protects just an expression and its environment.
        if frames.depth == frames.slots.len() {
            frames.slots.push(SmallVec::new());
        }
        frames.depth += 1;
        RootFrame {
            stack: self.clone(),
            depth: frames.depth,
        }
    }

    /// Rooted handles across all live frames, innermost-last ordering.
    pub fn roots(&self) -> impl Iterator<Item = ValueId> + '_ {
        // Collect eagerly: the iterator cannot borrow the RefCell across
        // collection-time mutation points without risking a borrow panic
        // if a finalizer evaluation roots new temporaries mid-trace.
        let mut snapshot = Vec::new();
        self.extend_roots(&mut snapshot);
        snapshot.into_iter()
    }

    pub(crate) fn extend_roots(&self, out: &mut Vec<ValueId>) {
        let frames = self.frames.borrow();
        out.extend(
            frames.slots[..frames.depth]
                .iter()
                .flat_map(|frame| frame.iter().copied()),
        );
    }

    pub fn frame_depth(&self) -> usize {
        self.frames.borrow().depth
    }
}

/// RAII guard for one root frame. Root additional handles with [`protect`].
///
/// [`protect`]: RootFrame::protect
pub struct RootFrame {
    stack: RootStack,
    /// The frame count including this frame at creation — the guard is
    /// innermost exactly while the stack depth matches.
    depth: usize,
}

impl RootFrame {
    /// Add a handle to this frame, keeping it live until the frame closes.
    /// The handle belongs to the frame this guard represents — never the
    /// innermost frame, which may be a younger nested activation: a value
    /// rooted "through" the wrong frame dies when that inner frame closes,
    /// exactly the use-after-close hole the frame discipline exists to
    /// prevent.
    #[inline]
    pub fn protect(&self, id: ValueId) -> ValueId {
        self.stack.frames.borrow_mut().slots[self.depth - 1].push(id);
        id
    }

    /// Retire one entry in protection order without disturbing younger
    /// frames or changing the indices of the remaining entries.
    pub fn retire(&self, index: usize, expected: ValueId) {
        let mut frames = self.stack.frames.borrow_mut();
        let entry = &mut frames.slots[self.depth - 1][index];
        assert_eq!(*entry, expected, "unexpected evaluation root");
        *entry = ValueId::NIL;
    }

    #[inline]
    pub(crate) fn protect_all(&self, ids: &[ValueId]) {
        let mut frames = self.stack.frames.borrow_mut();
        assert!(frames.depth >= self.depth, "frame guard outlives its frame");
        frames.slots[self.depth - 1].extend_from_slice(ids);
    }

    pub(crate) fn replace_all(&self, ids: &[ValueId]) {
        let mut frames = self.stack.frames.borrow_mut();
        assert!(frames.depth >= self.depth, "frame guard outlives its frame");
        let frame = &mut frames.slots[self.depth - 1];
        frame.clear();
        frame.extend_from_slice(ids);
    }
}

impl Drop for RootFrame {
    #[inline]
    fn drop(&mut self) {
        let Ok(mut frames) = self.stack.frames.try_borrow_mut() else {
            assert!(
                std::thread::panicking(),
                "root frame stack already mutably borrowed during drop"
            );
            return;
        };
        if frames.depth != self.depth {
            if std::thread::panicking() {
                frames.depth = frames.depth.min(self.depth.saturating_sub(1));
                let depth = frames.depth;
                frames.slots.truncate(depth);
                return;
            }
            assert!(
                frames.depth == self.depth,
                "root frame closed out of LIFO order — evaluator protocol violation"
            );
        }
        frames.depth -= 1;
        let slot = &mut frames.slots[self.depth - 1];
        if slot.spilled() {
            *slot = SmallVec::new();
        } else {
            slot.clear();
        }
    }
}

/// A stable token for a long-lived root. Copy-able and generation-checked:
/// releasing twice or after-table-reset is a no-op rather than a use-after-free.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RootToken {
    index: u32,
    generation: u32,
}

impl RootToken {
    /// Pack the token into a FFI-stable opaque handle — index in the low
    /// bits, generation above, so stale handles mismatch exactly as the
    /// generation check needs.
    pub fn to_bits(self) -> u64 {
        (self.index as u64) | ((self.generation as u64) << 32)
    }

    /// Unpack a handle produced by [`RootToken::to_bits`].
    pub fn from_bits(bits: u64) -> RootToken {
        RootToken {
            index: bits as u32,
            generation: (bits >> 32) as u32,
        }
    }
}

/// Stable roots for host-held handles and long-lived runtime caches.
///
/// Unlike the LIFO stack, table entries persist independently until
/// explicitly released — this backs `ValueHandle`-style host references.
#[derive(Debug, Default)]
pub struct RootTable {
    entries: Vec<RootEntry>,
    free_head: Option<u32>,
}

#[derive(Debug)]
enum RootEntry {
    Occupied {
        generation: u32,
        id: ValueId,
    },
    Free {
        generation: u32,
        next_free: Option<u32>,
    },
}

impl RootTable {
    pub fn new() -> RootTable {
        RootTable::default()
    }

    /// Register a long-lived root; the returned token releases it.
    pub fn register(&mut self, id: ValueId) -> RootToken {
        match self.free_head {
            Some(index) => {
                let entry = &mut self.entries[index as usize];
                let (generation, next_free) = match entry {
                    RootEntry::Free {
                        generation,
                        next_free,
                    } => (*generation, *next_free),
                    RootEntry::Occupied { .. } => unreachable!(),
                };
                let generation = generation.wrapping_add(1).max(1);
                *entry = RootEntry::Occupied { generation, id };
                self.free_head = next_free;
                RootToken { index, generation }
            }
            None => {
                assert!(
                    self.entries.len() < u32::MAX as usize,
                    "root table exceeded u32::MAX"
                );
                let index = self.entries.len() as u32;
                self.entries.push(RootEntry::Occupied { generation: 1, id });
                RootToken {
                    index,
                    generation: 1,
                }
            }
        }
    }

    /// The rooted handle for a valid token.
    pub fn get(&self, token: RootToken) -> Option<ValueId> {
        match self.entries.get(token.index as usize)? {
            RootEntry::Occupied { generation, id } if *generation == token.generation => Some(*id),
            _ => None,
        }
    }

    /// Replace the rooted value keeping the token's identity exactly as
    /// the facade's retained-slot write semantics need — handles survive
    /// writes, removal alone invalidates them. Returns false for a stale
    /// or released token.
    pub fn replace(&mut self, token: RootToken, id: ValueId) -> bool {
        let Some(entry) = self.entries.get_mut(token.index as usize) else {
            return false;
        };
        match entry {
            RootEntry::Occupied {
                generation,
                id: slot,
            } if *generation == token.generation => {
                *slot = id;
                true
            }
            _ => false,
        }
    }

    /// Release a root. Releasing twice is a harmless no-op.
    pub fn release(&mut self, token: RootToken) {
        let Some(entry) = self.entries.get_mut(token.index as usize) else {
            return;
        };
        let generation = match entry {
            RootEntry::Occupied { generation, .. } if *generation == token.generation => {
                *generation
            }
            _ => return,
        };
        *entry = RootEntry::Free {
            generation,
            next_free: self.free_head,
        };
        self.free_head = Some(token.index);
    }

    pub fn roots(&self) -> impl Iterator<Item = ValueId> + '_ {
        self.entries.iter().filter_map(|entry| match entry {
            RootEntry::Occupied { id, .. } => Some(*id),
            RootEntry::Free { .. } => None,
        })
    }

    pub fn live_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| matches!(e, RootEntry::Occupied { .. }))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_nest_and_release_in_order() {
        let stack = RootStack::new();
        let id = ValueId::new(7, 1);
        {
            let outer = stack.frame();
            outer.protect(id);
            assert_eq!(stack.frame_depth(), 1);
            {
                let inner = stack.frame();
                inner.protect(id);
                assert_eq!(stack.frame_depth(), 2);
                assert_eq!(stack.roots().count(), 2);
            }
            assert_eq!(stack.frame_depth(), 1);
            assert_eq!(outer.stack.frame_depth(), 1);
        }
        assert_eq!(stack.frame_depth(), 0);
        assert_eq!(stack.roots().count(), 0);
    }

    #[test]
    fn outer_frame_protect_survives_inner_frame_close() {
        // The exact hole in the innermost-frame write: a handle rooted
        // through the outer guard while an inner frame is open must land
        // in the outer frame, or it dies when the inner frame closes.
        let stack = RootStack::new();
        let outer_id = ValueId::new(11, 1);
        let inner_id = ValueId::new(12, 1);
        let outer = stack.frame();
        {
            let inner = stack.frame();
            outer.protect(outer_id);
            inner.protect(inner_id);
        }
        let rooted: Vec<ValueId> = stack.roots().collect();
        assert!(
            rooted.contains(&outer_id),
            "outer frame's handle must stay rooted after the inner frame closes"
        );
        assert!(
            !rooted.contains(&inner_id),
            "inner frame's handles close with their frame"
        );
        drop(outer);
        assert_eq!(stack.frame_depth(), 0);
    }

    #[test]
    fn spilled_frame_keeps_its_roots_when_an_inner_frame_closes() {
        let stack = RootStack::new();
        let outer = stack.frame();
        let values: Vec<_> = (1..=16).map(|index| ValueId::new(index, 1)).collect();
        {
            let inner = stack.frame();
            inner.protect(ValueId::new(17, 1));
            for &value in &values {
                outer.protect(value);
            }
        }
        assert_eq!(stack.roots().collect::<Vec<_>>(), values);
        drop(outer);
        assert_eq!(stack.roots().count(), 0);
    }

    #[test]
    #[should_panic(expected = "LIFO")]
    fn out_of_order_frame_close_panics() {
        let stack = RootStack::new();
        let outer = stack.frame();
        let _inner = stack.frame();
        // Dropping the outer first violates LIFO and must panic.
        drop(outer);
    }

    #[test]
    fn table_tokens_validate_and_invalidate() {
        let mut table = RootTable::new();
        let id = ValueId::new(3, 1);
        let token = table.register(id);
        assert_eq!(table.get(token), Some(id));
        table.release(token);
        assert_eq!(table.get(token), None);
        table.release(token); // double release is a no-op
        let token2 = table.register(id);
        assert_ne!(token, token2);
        assert_eq!(table.get(token2), Some(id));
    }
}
