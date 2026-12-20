//! Slot allocation, free-list reuse, generational invalidation, and payload sizing.

use super::{Heap, SlotState};
use crate::id::ValueId;
use crate::object::{RObject, Slot};

impl Heap {
    pub fn alloc(&mut self, body: RObject) -> ValueId {
        self.alloc_body(body, false)
    }

    fn alloc_body(&mut self, body: RObject, compact_integer_sequence: bool) -> ValueId {
        self.arena.allocations_since_gc += 1;
        // An allocation may still hold unrooted Rust temporaries. Request a
        // round now and let the evaluator service it at a rooted boundary.
        if self.arena.gctorture_wait > 0 {
            self.arena.gctorture_wait -= 1;
            if self.arena.gctorture_wait == 0 {
                self.arena.gc_requested = true;
                self.arena.gctorture_wait = self.arena.gctorture_gap;
            }
        }
        self.settle_storage();
        // Existing infallible call sites must still receive a valid handle.
        // Latch even transient growth across the cap for the next boundary.
        if self.arena.account_storage
            && self.limits.memory_cap_bytes.is_some()
            && self
                .check_allocation(self.allocation_cost(&body), 1)
                .is_err()
        {
            self.limits.memory_cap_tripped = true;
        }
        self.arena.padding += super::spare(&body);
        let payload = payload_estimate(&body);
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
        if let Some(cap) = self.limits.node_cap
            && self.arena.live_count + 1 > cap
        {
            self.limits.node_cap_tripped = true;
        }
        let atomic_leaf = matches!(
            body,
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
        );
        let make_slot = |generation| {
            let mut slot = Slot::new(generation, body);
            slot.flags
                .set_compact_integer_sequence(compact_integer_sequence);
            slot
        };
        let id = match self.arena.free_head {
            Some(free_index) => {
                let slot_entry = &mut self.arena.slots[free_index as usize];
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
                *slot_entry = SlotState::Occupied(make_slot(generation));
                self.arena.slots.set_occupied(free_index as usize, true);
                self.arena.atomic_leaf_generations[free_index as usize] =
                    if atomic_leaf { generation } else { 0 };
                self.arena.free_head = next_free;
                self.arena.live_count += 1;
                self.arena.peak_live_count = self.arena.peak_live_count.max(self.arena.live_count);
                ValueId::new(free_index, generation)
            }
            None => {
                assert!(
                    self.arena.slots.len() < u32::MAX as usize,
                    "arena slot table exceeded u32::MAX"
                );
                let slot_index = self.arena.slots.len() as u32;
                let generation = 1;
                self.arena
                    .slots
                    .push(SlotState::Occupied(make_slot(generation)));
                self.arena.marks.push(0);
                self.arena
                    .atomic_leaf_generations
                    .push(if atomic_leaf { generation } else { 0 });
                self.arena.live_count += 1;
                self.arena.peak_live_count = self.arena.peak_live_count.max(self.arena.live_count);
                ValueId::new(slot_index, generation)
            }
        };
        self.admit_payload(payload);
        if registers_weakref {
            self.register_weakref(id);
        }
        id
    }

    /// Install a symbol object using GNU's interned-symbol allocation
    /// discipline. Repeated occurrences of one symbol payload reuse the
    /// same node while that node remains live. The cache is not a root:
    /// generational validation rejects a collected handle, so transient
    /// symbols still reclaim exactly as ordinary heap objects do.
    pub fn install_symbol_object(
        &mut self,
        name: crate::intern::SymId,
        value: ValueId,
        internal: ValueId,
    ) -> ValueId {
        let key = (name, value, internal);
        if let Some(id) = self.arena.canonical_symbols.get(&key).copied()
            && matches!(
                self.object(id),
                Some(RObject::Symbol {
                    name: existing_name,
                    value: existing_value,
                    internal: existing_internal,
                }) if *existing_name == name && *existing_value == value && *existing_internal == internal
            )
        {
            return id;
        }
        let id = self.alloc(RObject::Symbol {
            name,
            value,
            internal,
        });
        self.arena.canonical_symbols.insert(key, id);
        id
    }

    /// Keep large and oversized integer ranges as lazy providers mirroring GNU
    /// R's `compact_intseq`. Short dense vectors avoid Rc/vtable overhead.
    pub fn alloc_integer_sequence(
        &mut self,
        sequence: crate::altrep::CompactSeq,
    ) -> Result<ValueId, crate::eval::EvalError> {
        if !sequence.fits_dense() || sequence.length() >= 64 {
            return Ok(self.alloc_body(RObject::Altrep(std::rc::Rc::new(sequence)), true));
        }
        self.check_allocation(sequence.length(), size_of::<i32>())?;
        let values = sequence.integer_values();
        let id = self.alloc_body(RObject::Integer(values), sequence.length() > 1);
        Ok(id)
    }

    /// Keep oversized real ranges as lazy providers mirroring GNU R's
    /// `compact_realseq` for `:` ranges that leave the `i32` bounds.
    pub fn alloc_real_sequence(&mut self, sequence: crate::altrep::CompactRealSeq) -> ValueId {
        self.alloc(RObject::Altrep(std::rc::Rc::new(sequence)))
    }

    /// Real widening of a known integer sequence is exact. Real-to-real
    /// coercion copies its values and can carry the same summary.
    pub fn widen_known_sequence(
        &mut self,
        source: ValueId,
    ) -> Result<Option<ValueId>, crate::eval::EvalError> {
        let Some(slot) = self
            .get(source)
            .filter(|s| s.flags.compact_integer_sequence())
        else {
            return Ok(None);
        };
        let (values, sum) = match &slot.body {
            RObject::Integer(values) => {
                self.check_allocation(values.len(), size_of::<f64>())?;
                (
                    values.iter().map(|&v| f64::from(v)).collect(),
                    self.sequence_sum(source),
                )
            }
            RObject::Real(values) => {
                self.check_allocation(values.len(), size_of::<f64>())?;
                (values.clone(), self.sequence_sum(source))
            }
            RObject::Altrep(provider) => {
                let Some(seq) = provider.compact_integer_sequence() else {
                    return Ok(None);
                };
                if !seq.fits_dense() {
                    return Ok(None);
                }
                let len = seq.length();
                self.check_allocation(len, size_of::<f64>())?;
                let first = f64::from(seq.first());
                let inc = f64::from(seq.increment());
                let values = (0..len).map(|i| first + inc * i as f64).collect();
                (values, Some(seq.sum()))
            }
            _ => return Ok(None),
        };
        let id = self.alloc_body(RObject::Real(values), true);
        if let Some(sum) = sum {
            self.arena.sequence_sums.insert(id, sum);
        }
        Ok(Some(id))
    }

    pub fn sequence_sum(&self, id: ValueId) -> Option<f64> {
        self.arena.sequence_sums.get(&id).copied()
    }

    pub(crate) fn retain_sequence_sums(&mut self, mut is_live: impl FnMut(ValueId) -> bool) {
        self.arena.sequence_sums.retain(|&id, _| is_live(id));
    }

    pub(crate) fn retain_canonical_symbols(&mut self, mut is_live: impl FnMut(ValueId) -> bool) {
        self.arena
            .canonical_symbols
            .retain(|_, &mut id| is_live(id));
    }

    /// Record the imported compiled closure's bytecode object exactly as
    /// GNU's body slot arranges — deserialization shadows the executable
    /// source expression into the closure body while the original bytecode
    /// object stays reachable through this association.
    pub fn register_compiled_body(&mut self, closure: ValueId, bytecode: ValueId) {
        if self.arena.compiled_bodies.insert(closure, bytecode) != Some(bytecode) {
            self.invalidate_package_edges(closure);
        }
    }

    /// The bytecode object an imported compiled closure was deserialized
    /// from, exactly as GNU's `BODY(closure)` answers the BCODESXP body.
    pub fn compiled_body(&self, closure: ValueId) -> Option<ValueId> {
        self.arena.compiled_bodies.get(&closure).copied()
    }

    /// Drop the compiled-body association — GNU's body replacement and
    /// environment assignment both decompile the closure, and the pure
    /// world mirrors that by construction since replacement builds a fresh
    /// closure object; in-place mutations withdraw the association here.
    pub fn withdraw_compiled_body(&mut self, closure: ValueId) {
        if self.arena.compiled_bodies.remove(&closure).is_some() {
            self.invalidate_package_edges(closure);
        }
    }

    pub(crate) fn retain_compiled_bodies(&mut self, mut is_live: impl FnMut(ValueId) -> bool) {
        self.arena.compiled_bodies.retain(|&id, _| is_live(id));
    }

    /// True when the handle currently addresses a live object.
    /// Live object count for stats reporting exactly as gc() surfaces.
    pub fn live_object_count(&self) -> usize {
        self.arena.live_count
    }

    /// Borrow each occupied body once without cloning payloads or expanding ALTREP.
    pub fn live_objects(&self) -> impl Iterator<Item = &RObject> {
        self.arena.slots.iter().filter_map(|slot| match slot {
            SlotState::Occupied(slot) => Some(&slot.body),
            SlotState::Free { .. } => None,
        })
    }

    pub fn live_count(&self) -> usize {
        self.arena.live_count
    }

    pub fn dec_live(&mut self) {
        self.arena.live_count = self.arena.live_count.saturating_sub(1);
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
        // Environments mutate their frames in place after allocation, so
        // counting frame capacity here would make sweep subtract bytes that
        // alloc never added and introduce HashMap capacity jitter into GC.
        RObject::Bytecode(chunk) => chunk.code.capacity().saturating_add(
            chunk
                .constants
                .capacity()
                .saturating_mul(size_of::<ValueId>()),
        ),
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

    #[test]
    fn interned_symbol_installation_reuses_only_identical_live_payloads() {
        let mut heap = Heap::new();
        let mut interner = crate::intern::SymbolInterner::new();
        let name = interner.intern_symbol("shared.symbol");
        let baseline = heap.live_count();

        let first = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        let second = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        assert_eq!(first, second);
        assert_eq!(heap.live_count(), baseline + 1);

        // The symbol's GNU payload lanes remain part of the identity:
        // a parse-time NIL/NIL symbol never aliases a deserialized
        // UNBOUND/NIL symbol merely because the print name matches.
        let deserialized = heap.install_symbol_object(name, ValueId::UNBOUND, ValueId::NIL);
        assert_ne!(first, deserialized);
        assert_eq!(heap.live_count(), baseline + 2);
        assert_eq!(
            heap.install_symbol_object(name, ValueId::UNBOUND, ValueId::NIL),
            deserialized
        );
        assert_eq!(heap.live_count(), baseline + 2);
    }

    #[test]
    fn interned_symbol_cache_does_not_root_dead_nodes() {
        let mut heap = Heap::new();
        let mut interner = crate::intern::SymbolInterner::new();
        let name = interner.intern_symbol("collectible.symbol");
        let first = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);

        let stack = crate::roots::RootStack::new();
        let table = crate::roots::RootTable::default();
        let extra = [];
        let roots = crate::gc::RootSet {
            stack: &stack,
            table: &table,
            extra: &extra,
        };
        crate::gc::collect(&mut heap, &roots);
        assert!(heap.object(first).is_none());

        let second = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        assert_ne!(first, second);
        assert!(heap.object(second).is_some());
    }
}
