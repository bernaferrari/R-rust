#![forbid(unsafe_code)]
//! Generational value handles.

/// An 8-byte `Copy` generational handle into the heap.
///
/// A handle is valid only while its slot carries the same generation; after
/// collection frees and reuses the slot the generation bumps and stale
/// handles are rejected rather than dereferenced.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueId {
    slot: u32,
    generation: u32,
}

impl Default for ValueId {
    fn default() -> Self {
        ValueId::NIL
    }
}

impl ValueId {
    /// Sentinel generation reserved for constants that never address the heap.
    const SENTINEL_GEN: u32 = u32::MAX;

    /// The nil object — R's `NULL`.
    pub const NIL: ValueId = ValueId::sentinel(0);
    /// The missing-argument marker.
    pub const MISSING: ValueId = ValueId::sentinel(1);
    /// The unbound-value marker inside environments.
    pub const UNBOUND: ValueId = ValueId::sentinel(2);
    /// The empty environment — the termination of every enclosure chain.
    pub const EMPTY_ENV: ValueId = ValueId::sentinel(3);
    /// The base environment sentinel; bound to a real heap object at boot.
    pub const BASE_ENV: ValueId = ValueId::sentinel(4);
    /// The global environment sentinel; bound to a real heap object per session.
    pub const GLOBAL_ENV: ValueId = ValueId::sentinel(5);
    /// The no-call-attribution marker — GNU's conditionCall arranging NULL
    /// for a deliberately call-less error (stop's call.=FALSE exactly): the
    /// error in flight carries no rendering context, and unwinding frames
    /// must never overwrite the decision with their own invocation.
    pub const NO_CALL: ValueId = ValueId::sentinel(6);
    /// The promise-forcing reentrancy marker. Distinct from MISSING because
    /// the missing object is itself a legitimate forced value — a promise
    /// whose expression extracts a defaultless formal caches MISSING, and a
    /// shared marker would read the cache as still-under-evaluation exactly
    /// as the removeSource recursion arranged.
    pub const FORCING: ValueId = ValueId::sentinel(7);
    /// The no-explicit-target marker for `RSignal::Return` (meaning the
    /// immediately enclosing closure, e.g. `UseMethod`), avoiding an extra
    /// `Option<ValueId>` word on every `EvalResult`.
    pub const NO_TARGET: ValueId = ValueId::sentinel(8);

    const fn sentinel(tag: u32) -> ValueId {
        ValueId {
            slot: u32::MAX,
            generation: Self::SENTINEL_GEN - tag,
        }
    }

    pub const fn new(slot: u32, generation: u32) -> ValueId {
        ValueId { slot, generation }
    }

    /// True when this handle is a reserved constant rather than a heap address.
    pub fn is_sentinel(self) -> bool {
        self.slot == u32::MAX
    }

    pub fn slot_index(self) -> Option<usize> {
        if self.is_sentinel() {
            None
        } else {
            Some(self.slot as usize)
        }
    }

    pub fn generation(self) -> u32 {
        self.generation
    }
}

impl std::fmt::Debug for ValueId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_sentinel() {
            let name = match *self {
                ValueId::NIL => "NIL",
                ValueId::MISSING => "MISSING",
                ValueId::UNBOUND => "UNBOUND",
                ValueId::EMPTY_ENV => "EMPTY_ENV",
                ValueId::BASE_ENV => "BASE_ENV",
                ValueId::GLOBAL_ENV => "GLOBAL_ENV",
                ValueId::NO_CALL => "NO_CALL",
                ValueId::FORCING => "FORCING",
                ValueId::NO_TARGET => "NO_TARGET",
                _ => "SENTINEL?",
            };
            write!(f, "ValueId::{name}")
        } else {
            write!(f, "ValueId({}#{})", self.slot, self.generation)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinels_are_distinct_and_not_heap_addresses() {
        let all = [
            (ValueId::NIL, "ValueId::NIL"),
            (ValueId::MISSING, "ValueId::MISSING"),
            (ValueId::UNBOUND, "ValueId::UNBOUND"),
            (ValueId::EMPTY_ENV, "ValueId::EMPTY_ENV"),
            (ValueId::BASE_ENV, "ValueId::BASE_ENV"),
            (ValueId::GLOBAL_ENV, "ValueId::GLOBAL_ENV"),
            (ValueId::NO_CALL, "ValueId::NO_CALL"),
            (ValueId::FORCING, "ValueId::FORCING"),
            (ValueId::NO_TARGET, "ValueId::NO_TARGET"),
        ];
        for (i, &(a, expected_debug)) in all.iter().enumerate() {
            assert!(a.is_sentinel());
            assert_eq!(a.slot_index(), None);
            assert_eq!(format!("{a:?}"), expected_debug);
            for &(b, _) in all.iter().skip(i + 1) {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn value_id_is_copy_and_eight_bytes() {
        assert_eq!(std::mem::size_of::<ValueId>(), 8);
        fn assert_copy<T: Copy>() {}
        assert_copy::<ValueId>();
    }
}
