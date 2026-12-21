//! Heap backing storage. Pages never move or release a generation on sweep.
//! Only the small directory and the two dense GC indices grow geometrically.
use super::{Heap, SlotState, payload_estimate};
use crate::{eval::EvalError, id::ValueId, object::RObject};

const PAGE: usize = 512;
// After a burst of allocations most slots on a page can be free for
// thousands of collections. Keep one bit per slot in the page directory
// (charged by size_of::<Page>), so a sweep need not read those slots.
#[derive(Debug)]
struct Page {
    slots: Vec<SlotState>,
    occupied: [u64; PAGE / 64],
}

#[derive(Debug, Default)]
pub(crate) struct Slots {
    pages: Vec<Page>,
    len: usize,
    bytes: usize,
}

impl Slots {
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    pub(super) fn get(&self, i: usize) -> Option<&SlotState> {
        self.pages.get(i / PAGE)?.slots.get(i % PAGE)
    }
    pub(super) fn get_mut(&mut self, i: usize) -> Option<&mut SlotState> {
        self.pages.get_mut(i / PAGE)?.slots.get_mut(i % PAGE)
    }
    pub(super) fn iter(&self) -> impl Iterator<Item = &SlotState> {
        self.pages.iter().flat_map(|page| &page.slots)
    }
    pub(super) fn get_disjoint_mut(&mut self, [i, j]: [usize; 2]) -> Option<[&mut SlotState; 2]> {
        if i / PAGE == j / PAGE {
            self.pages
                .get_mut(i / PAGE)?
                .slots
                .get_disjoint_mut([i % PAGE, j % PAGE])
                .ok()
        } else {
            let [a, b] = self.pages.get_disjoint_mut([i / PAGE, j / PAGE]).ok()?;
            Some([a.slots.get_mut(i % PAGE)?, b.slots.get_mut(j % PAGE)?])
        }
    }
    pub(crate) fn occupied_block(&self, block: usize) -> u64 {
        self.pages[block / (PAGE / 64)].occupied[block % (PAGE / 64)]
    }

    pub(crate) fn set_occupied(&mut self, index: usize, occupied: bool) {
        let bits = &mut self.pages[index / PAGE].occupied[(index % PAGE) / 64];
        let bit = 1 << (index % 64);
        debug_assert_ne!(*bits & bit != 0, occupied);
        if occupied {
            *bits |= bit;
        } else {
            *bits &= !bit;
        }
    }

    pub(super) fn push(&mut self, slot: SlotState) {
        if self.len / PAGE == self.pages.len() {
            let page = Vec::with_capacity(PAGE);
            self.bytes += page.capacity() * size_of::<SlotState>();
            self.pages.push(Page {
                slots: page,
                occupied: [0; PAGE / 64],
            });
        }
        self.pages[self.len / PAGE].slots.push(slot);
        self.set_occupied(self.len, true);
        self.len += 1;
    }
}

impl std::ops::Index<usize> for Slots {
    type Output = SlotState;
    fn index(&self, index: usize) -> &Self::Output {
        &self.pages[index / PAGE].slots[index % PAGE]
    }
}
impl std::ops::IndexMut<usize> for Slots {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.pages[index / PAGE].slots[index % PAGE]
    }
}

// String elements have a conservative eight-byte logical allowance. Retain
// at least that much without charging the same physical bytes twice.
pub(crate) fn spare(body: &RObject) -> usize {
    fn bytes<T>(v: &Vec<T>) -> usize {
        v.capacity() * size_of::<T>()
    }
    let capacity = match body {
        RObject::Integer(v) | RObject::Logical(v) => bytes(v),
        RObject::Real(v) => bytes(v),
        RObject::Complex(v) => bytes(v),
        RObject::String(v) => bytes(v),
        RObject::Raw(v) => bytes(v),
        RObject::List(v) | RObject::Expression(v) => bytes(v),
        _ => return 0,
    };
    capacity.saturating_sub(payload_estimate(body))
}

impl Heap {
    /// A mutable slot borrow is exclusive. Only that slot can have changed
    /// since the previous borrow. Include the change even in read-only queries
    /// made immediately after a caller reserves, truncates or replaces a Vec.
    pub(super) fn adjusted_storage(&self) -> (usize, usize) {
        let mut logical = self.arena.payload_bytes;
        let mut padding = self.arena.padding;
        if let Some((i, old, extra)) = self.arena.borrowed_storage
            && let SlotState::Occupied(slot) = &self.arena.slots[i]
        {
            debug_assert!(logical >= old);
            debug_assert!(padding >= extra);
            logical = logical
                .saturating_sub(old)
                .saturating_add(payload_estimate(&slot.body));
            padding = padding
                .saturating_sub(extra)
                .saturating_add(spare(&slot.body));
        }
        (logical, padding)
    }

    pub(crate) fn settle_storage(&mut self) {
        if self.arena.borrowed_storage.is_some() {
            let (logical, padding) = self.adjusted_storage();
            self.arena.borrowed_storage = None;
            if (logical, padding) != (self.arena.payload_bytes, self.arena.padding) {
                self.arena.payload_bytes = logical;
                self.arena.padding = padding;
                self.admit_payload(0);
            }
        }
    }

    pub(super) fn storage_overhead(&self, padding: usize) -> usize {
        let a = &self.arena;
        padding
            .saturating_add(a.slots.bytes)
            .saturating_add(a.slots.pages.capacity() * size_of::<Page>())
            .saturating_add(a.atomic_leaf_generations.capacity() * size_of::<u32>())
            .saturating_add(a.marks.capacity() * size_of::<u32>())
    }

    /// Include slot pages, generation tags, reusable collection marks and
    /// unused vector capacity in the existing host byte ceiling. This does
    /// not estimate total process memory or opaque external allocations.
    pub fn set_resident_limit(&mut self, limit: Option<usize>) {
        self.arena.account_storage = true;
        self.limits.memory_cap_bytes = limit;
    }

    /// Admit an object before changing live counts, generations or free links.
    /// On growth include simultaneous old and new backing allocations.
    pub fn try_alloc(&mut self, body: RObject) -> Result<ValueId, EvalError> {
        self.settle_storage();
        if self
            .limits
            .node_cap
            .is_some_and(|cap| self.live_count() >= cap)
        {
            return Err(EvalError::TypeError("arena node limit exceeded"));
        }
        self.check_allocation(self.allocation_cost(&body), 1)?;
        Ok(self.alloc(body))
    }

    pub(super) fn allocation_cost(&self, body: &RObject) -> usize {
        let mut cost = payload_estimate(body);
        if !self.arena.account_storage {
            return cost;
        }
        cost = cost.saturating_add(spare(body));
        if self.arena.free_head.is_some() {
            return cost;
        }
        let slots = &self.arena.slots;
        if slots.len.is_multiple_of(PAGE) {
            cost = cost.saturating_add(PAGE * size_of::<SlotState>());
            if slots.pages.len() == slots.pages.capacity() {
                cost = cost.saturating_add(
                    slots
                        .pages
                        .len()
                        .saturating_mul(2)
                        .max(4)
                        .saturating_mul(size_of::<Page>()),
                );
            }
        }
        for index in [&self.arena.atomic_leaf_generations, &self.arena.marks] {
            if index.len() == index.capacity() {
                cost = cost.saturating_add(
                    index
                        .len()
                        .saturating_mul(2)
                        .max(4)
                        .saturating_mul(size_of::<u32>()),
                );
            }
        }
        cost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc;

    #[test]
    fn resident_limit_accounts_for_pages_marks_and_spare_capacity() {
        let mut heap = Heap::new();
        heap.set_resident_limit(None);

        let before = heap.payload_bytes();
        let mut padded = Vec::with_capacity(4096);
        padded.push(1_i32);
        let expected_spare = padded.capacity() * size_of::<i32>() - size_of::<i32>();
        let id = heap.alloc(RObject::Integer(padded));
        let after = heap.payload_bytes();
        assert!(
            after >= before + size_of::<i32>() + expected_spare,
            "spare vector capacity must be counted in resident bytes: before={before} after={after} spare={expected_spare}"
        );

        // A tight limit rejects try_alloc before changing slot counts or free list.
        let live_before = heap.live_count();
        let slots_before = heap.arena.slots.len();
        heap.set_resident_limit(Some(after + 1024));
        let mut huge_spare = Vec::with_capacity(4096);
        huge_spare.push(0_f64);
        assert!(heap.try_alloc(RObject::Real(huge_spare)).is_err());
        assert_eq!(heap.live_count(), live_before);
        assert_eq!(heap.arena.slots.len(), slots_before);
        assert!(!heap.limits.memory_cap_tripped);

        // Sweeping the padded vector releases its spare padding cleanly.
        let _ = id;
        heap.set_resident_limit(None);
        let stack = crate::roots::RootStack::new();
        let table = crate::roots::RootTable::new();
        let outcome = gc::collect(
            &mut heap,
            &gc::RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
        assert!(outcome.collected >= 1);
        assert_eq!(heap.arena.padding, 0);
        assert_eq!(heap.arena.marks.len(), heap.arena.slots.len());
    }

    #[test]
    fn borrowed_storage_tracks_in_place_growth_and_truncation() {
        let mut heap = Heap::new();
        heap.set_resident_limit(None);

        let id = heap.alloc(RObject::Integer(vec![1, 2, 3, 4]));
        let base_bytes = heap.payload_bytes();

        if let Some(RObject::Integer(v)) = heap.object_mut(id) {
            v.reserve_exact(2048);
        }
        let grown_bytes = heap.payload_bytes();
        assert!(
            grown_bytes >= base_bytes + 2048 * size_of::<i32>(),
            "mutable capacity growth must be visible immediately: base={base_bytes} grown={grown_bytes}"
        );

        // Shrinking via a second mutable borrow settles cleanly and keeps sweep balanced.
        if let Some(RObject::Integer(v)) = heap.object_mut(id) {
            v.clear();
            v.shrink_to_fit();
        }
        let shrunk_bytes = heap.payload_bytes();
        assert!(shrunk_bytes <= base_bytes);

        let stack = crate::roots::RootStack::new();
        let table = crate::roots::RootTable::new();
        let _ = gc::collect(
            &mut heap,
            &gc::RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
        assert_eq!(heap.arena.padding, 0);
    }

    #[test]
    fn retired_slot_cannot_bypass_next_page_admission() {
        let mut heap = Heap::new();
        heap.set_resident_limit(None);
        let stack = crate::roots::RootStack::new();
        let frame = stack.frame();
        for _ in 1..PAGE {
            frame.protect(heap.alloc(RObject::S4Object));
        }
        let last = heap.alloc(RObject::S4Object);
        heap.get_mut(last).unwrap().generation = u32::MAX;
        let result = gc::collect(
            &mut heap,
            &gc::RootSet {
                stack: &stack,
                table: &crate::roots::RootTable::new(),
                extra: &[],
            },
        );
        assert_eq!(result.collected, 1);
        assert_eq!(heap.arena.free_head, None);
        heap.set_resident_limit(Some(heap.payload_bytes() + 64));
        assert!(heap.try_alloc(RObject::S4Object).is_err());
        assert_eq!(heap.arena.slots.len(), PAGE);
        assert_eq!(heap.live_count(), PAGE - 1);

        heap.set_resident_limit(None);
        let fresh = heap.try_alloc(RObject::S4Object).unwrap();
        assert_eq!(fresh.slot_index(), Some(PAGE));
        assert!(!heap.is_live(last));
    }

    #[test]
    fn page_boundary_growth_is_admitted_before_allocating_next_page() {
        let mut heap = Heap::new();
        heap.set_resident_limit(None);
        let roots = heap.eval.eval_roots.frame();
        while !heap.arena.slots.len().is_multiple_of(PAGE) || heap.arena.slots.len() == 0 {
            let id = heap.alloc(RObject::Integer(vec![]));
            roots.protect(id);
        }
        assert!(heap.arena.free_head.is_none());
        let before_slots = heap.arena.slots.len();
        let before_live = heap.live_count();
        let current = heap.payload_bytes();
        // Leave room for the tiny payload, but not for a whole new slot page.
        heap.set_resident_limit(Some(current + 64));
        assert!(heap.try_alloc(RObject::Integer(vec![1])).is_err());
        assert_eq!(heap.arena.slots.len(), before_slots);
        assert_eq!(heap.live_count(), before_live);
        assert!(!heap.limits.memory_cap_tripped);
    }
}
