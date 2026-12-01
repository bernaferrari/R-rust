//! Weak-reference registration order and pending-finalizer queue ownership.

use super::Heap;
use crate::id::ValueId;

impl Heap {
    /// Register one live weak reference at allocation time. GNU prepends
    /// registrations to its intrusive weakref chain; the pure heap records
    /// a monotonic epoch instead, which gives the same newest-first scan
    /// order without storing link fields in the object representation.
    pub(crate) fn register_weakref(&mut self, id: ValueId) {
        self.arena.next_weakref_epoch = self.arena.next_weakref_epoch.wrapping_add(1);
        self.arena
            .weakref_epochs
            .insert(id, self.arena.next_weakref_epoch);
    }

    /// Every registered weakref handle, unordered. Registration itself is
    /// an intrinsic reachability root exactly as GNU's global weakref chain.
    pub(crate) fn registered_weakref_ids(&self) -> Vec<ValueId> {
        self.arena.weakref_epochs.keys().copied().collect()
    }

    /// Registered weakrefs in newest-first order — GNU's finalizer scan
    /// order when several keys become unreachable in one collection.
    pub(crate) fn registered_weakrefs_newest_first(&self) -> Vec<(ValueId, u64)> {
        let mut entries: Vec<(ValueId, u64)> = self
            .arena
            .weakref_epochs
            .iter()
            .map(|(id, epoch)| (*id, *epoch))
            .collect();
        entries.sort_by(|(_, left), (_, right)| right.cmp(left));
        entries
    }

    /// Remove one registration exactly as GNU unlinks a finalized or swept
    /// weakref from the global chain. Stale entries are harmless no-ops.
    pub fn release_weakref_registration(&mut self, id: ValueId) {
        self.arena.weakref_epochs.remove(&id);
    }
}
