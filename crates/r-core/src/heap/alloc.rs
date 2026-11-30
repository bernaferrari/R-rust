//! Slot allocation, free-list reuse, generational invalidation, and payload sizing.

use super::{Heap, SlotState};
use crate::id::ValueId;
use crate::object::{RObject, Slot};

impl Heap {
    pub fn alloc(&mut self, body: RObject) -> ValueId {
        self.allocations_since_gc += 1;
        self.payload_bytes += payload_estimate(&body);
        self.peak_payload_bytes = self.peak_payload_bytes.max(self.payload_bytes);
        // Weakref allocation is registration exactly as GNU's NewWeakRef:
        // a live key enters the heap-owned ordering table before the object
        // can be exposed to user code. NIL-key references are unregistered
        // serialization shells, exactly as GNU's load path arranges.
        let registers_weakref = matches!(
            &body,
            RObject::WeakRef { key, .. } if *key != ValueId::NIL
        );
        // Admission accounting — the cap crossing sticks because the
        // allocation genuinely happened over budget; boundary collection
        // can reclaim the object afterward without erasing that fact.
        if let Some(cap) = self.memory_cap_bytes
            && self.payload_bytes > cap {
                self.memory_cap_tripped = true;
            }
        if let Some(cap) = self.node_cap
            && self.live_count + 1 > cap {
                self.node_cap_tripped = true;
            }
        let id = match self.free_head {
            Some(free_index) => {
                let slot_entry = &mut self.slots[free_index as usize];
                let (generation, next_free) = match slot_entry {
                    SlotState::Free {
                        generation,
                        next_free,
                    } => (*generation, *next_free),
                    SlotState::Occupied(_) => unreachable!("free list points at occupied slot"),
                };
                // Reuse with a bumped generation so prior handles to this
                // slot are invalidated.
                let generation = generation.wrapping_add(1).max(1);
                *slot_entry = SlotState::Occupied(Slot::new(generation, body));
                self.free_head = next_free;
                self.live_count += 1;
                self.peak_live_count = self.peak_live_count.max(self.live_count);
                ValueId::new(free_index, generation)
            }
            None => {
                debug_assert!(self.slots.len() < u32::MAX as usize);
                let slot_index = self.slots.len() as u32;
                let generation = 1;
                self.slots
                    .push(SlotState::Occupied(Slot::new(generation, body)));
                self.live_count += 1;
                self.peak_live_count = self.peak_live_count.max(self.live_count);
                ValueId::new(slot_index, generation)
            }
        };
        if registers_weakref {
            self.register_weakref(id);
        }
        id
    }

    /// True when the handle currently addresses a live object.
    /// Live object count for stats reporting exactly as gc() surfaces.
    pub fn live_object_count(&self) -> usize {
        self.live_count
    }

    pub fn live_count(&self) -> usize {
        self.live_count
    }

    pub fn dec_live(&mut self) {
        self.live_count = self.live_count.saturating_sub(1);
    }
}

pub fn payload_estimate(body: &RObject) -> usize {
    match body {
        RObject::Logical(v) | RObject::Integer(v) => v.len() * 4,
        RObject::Real(v) => v.len() * 8,
        RObject::Complex(v) => v.len() * 16,
        RObject::Raw(v) => v.len(),
        RObject::String(v) => v.len() * 8,
        RObject::List(v) | RObject::Expression(v) => v.len() * 8,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_get_roundtrip() {
        let mut heap = Heap::new();
        let id = heap.alloc(RObject::Real(vec![1.0, 2.0, 3.0]));
        assert!(heap.is_live(id));
        match heap.object(id) {
            Some(RObject::Real(v)) => assert_eq!(v, &[1.0, 2.0, 3.0]),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn sentinel_handles_are_not_heap_objects() {
        let heap = Heap::new();
        assert!(heap.object(ValueId::NIL).is_none());
        assert!(heap.is_live(ValueId::NIL));
    }
}
