//! In-place ALTREP materialization and its heap-occupancy accounting.

use super::Heap;
use crate::altrep::materialization_is_valid;
use crate::heap::payload_estimate;
use crate::id::ValueId;
use crate::object::RObject;

/// Why an ALTREP object could not be expanded honestly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltrepMaterializeError {
    /// The handle is stale or otherwise does not name a live heap object.
    MissingObject,
    /// The provider cannot produce a dense representation through any of its
    /// declared element or bulk methods.
    ProviderCannotMaterialize,
    /// The provider produced a vector whose type or length contradicts its
    /// declared logical type and length.
    InvalidMaterialization,
}

impl std::fmt::Display for AltrepMaterializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AltrepMaterializeError::MissingObject => write!(f, "ALTREP object handle is not live"),
            AltrepMaterializeError::ProviderCannotMaterialize => {
                write!(f, "ALTREP provider cannot materialize")
            }
            AltrepMaterializeError::InvalidMaterialization => {
                write!(
                    f,
                    "ALTREP materialization does not match its provider contract"
                )
            }
        }
    }
}

impl std::error::Error for AltrepMaterializeError {}

impl Heap {
    /// Expand an ALTREP object in place into its dense vector representation.
    ///
    /// The object's `ValueId`, attributes, flags, and graph identity are
    /// unchanged — exactly GNU's datum-pointer expansion discipline, where
    /// materialization is representation repair rather than duplication. The
    /// dense payload enters the same occupancy accounting as an allocation:
    /// peak payload bytes advance immediately, byte-cap crossings stick, and
    /// sweep-side payload subtraction remains balanced because the object now
    /// carries the dense body that will eventually be freed.
    ///
    /// Returns `Ok(true)` when this call expanded an ALTREP and `Ok(false)`
    /// when the object was already an ordinary non-ALTREP value.
    pub fn materialize_altrep(&mut self, id: ValueId) -> Result<bool, AltrepMaterializeError> {
        let (provider, old_payload) = match self.object(id) {
            Some(object @ RObject::Altrep(provider)) => {
                (provider.clone(), payload_estimate(object))
            }
            Some(_) => return Ok(false),
            None => return Err(AltrepMaterializeError::MissingObject),
        };
        let body = provider
            .materialize()
            .ok_or(AltrepMaterializeError::ProviderCannotMaterialize)?;
        if !materialization_is_valid(provider.as_ref(), &body) {
            return Err(AltrepMaterializeError::InvalidMaterialization);
        }
        let new_payload = payload_estimate(&body);
        let Some(slot) = self.get_mut(id) else {
            return Err(AltrepMaterializeError::MissingObject);
        };
        slot.body = body;
        // Read-only expansion preserves GNU's compact wire representation.
        // A subsequent mutable borrow drops this provenance in slot_mut.
        slot.compact_integer_sequence = provider.compact_integer_sequence().is_some()
            || provider.compact_real_sequence().is_some();
        if new_payload >= old_payload {
            self.admit_payload(new_payload - old_payload);
        } else {
            self.dec_payload(old_payload - new_payload);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::altrep::CompactSeq;
    use crate::gc::{self, RootSet};
    use crate::object::{AltrepLogicalType, AltrepProvider};
    use crate::roots::{RootStack, RootTable};
    use std::rc::Rc;

    fn compact_range(first: i32, last: i32) -> Rc<dyn AltrepProvider> {
        Rc::new(CompactSeq::int_range(first, last).expect("test range is valid"))
    }

    fn collect_empty(heap: &mut Heap) {
        let stack = RootStack::new();
        let table = RootTable::new();
        gc::collect(
            heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
    }

    #[test]
    fn compact_seq_materializes_in_place_with_exact_payload_accounting() {
        let mut heap = Heap::new();
        let id = heap.alloc(RObject::Altrep(compact_range(1, 4)));
        assert_eq!(
            heap.payload_bytes(),
            0,
            "compact representation has no dense payload"
        );

        assert_eq!(heap.materialize_altrep(id), Ok(true));

        assert!(
            matches!(heap.object(id), Some(RObject::Integer(values)) if values == &[1, 2, 3, 4])
        );
        assert_eq!(
            heap.live_count(),
            1,
            "expansion is representation repair, not allocation"
        );
        assert_eq!(heap.payload_bytes(), 16);
        assert_eq!(heap.peak_payload_bytes(), 16);
        assert_eq!(
            heap.materialize_altrep(id),
            Ok(false),
            "plain vectors are already materialized"
        );
        assert_eq!(heap.payload_bytes(), 16);
    }

    #[test]
    fn materialization_expansion_trips_the_same_sticky_memory_cap_as_allocation() {
        let mut heap = Heap::new();
        heap.limits.memory_cap_bytes = Some(12);
        let id = heap.alloc(RObject::Altrep(compact_range(1, 4)));
        assert!(
            !heap.limits.memory_cap_tripped,
            "compact representation does not itself cross the cap"
        );

        assert_eq!(heap.materialize_altrep(id), Ok(true));

        assert!(heap.limits.memory_cap_tripped);
        assert_eq!(heap.payload_bytes(), 16);
        assert_eq!(heap.peak_payload_bytes(), 16);
    }

    #[test]
    fn swept_materialized_payload_leaves_the_accounting_balanced() {
        let mut heap = Heap::new();
        let id = heap.alloc(RObject::Altrep(compact_range(1, 3)));
        assert_eq!(heap.materialize_altrep(id), Ok(true));
        assert_eq!(heap.payload_bytes(), 12);

        collect_empty(&mut heap);

        assert!(!heap.is_live(id));
        assert_eq!(heap.payload_bytes(), 0);
        assert_eq!(
            heap.peak_payload_bytes(),
            12,
            "peaks remain high-water evidence"
        );
    }

    #[derive(Debug)]
    struct EdgeProvider {
        edge: ValueId,
    }

    impl AltrepProvider for EdgeProvider {
        fn len(&self) -> usize {
            1
        }

        fn logical_type(&self) -> AltrepLogicalType {
            AltrepLogicalType::Integer
        }

        fn elt_int(&self, index: usize) -> Option<i32> {
            (index == 0).then_some(1)
        }

        fn trace_edges(&self, out: &mut Vec<ValueId>) {
            out.push(self.edge);
        }
    }

    #[test]
    fn gc_scans_provider_edges_and_materialization_releases_that_dependency() {
        let mut heap = Heap::new();
        let edge = heap.alloc(RObject::Real(vec![9.0]));
        let id = heap.alloc(RObject::Altrep(Rc::new(EdgeProvider { edge })));
        let retained = heap.arena.retained_roots.register(id);

        collect_empty(&mut heap);
        assert!(heap.is_live(id));
        assert!(
            heap.is_live(edge),
            "the provider edge must be traced through the rooted ALTREP"
        );

        assert_eq!(heap.materialize_altrep(id), Ok(true));
        collect_empty(&mut heap);
        assert!(
            heap.is_live(id),
            "the rooted object itself survives expansion"
        );
        assert!(
            !heap.is_live(edge),
            "the dense vector no longer depends on provider-held state"
        );
        heap.arena.retained_roots.release(retained);
    }

    #[derive(Debug)]
    struct WrongTypeProvider;

    impl AltrepProvider for WrongTypeProvider {
        fn len(&self) -> usize {
            1
        }

        fn logical_type(&self) -> AltrepLogicalType {
            AltrepLogicalType::Integer
        }

        fn materialize(&self) -> Option<RObject> {
            Some(RObject::Real(vec![1.0]))
        }
    }

    #[test]
    fn dishonest_materialization_is_rejected_without_mutating_the_object() {
        let mut heap = Heap::new();
        let id = heap.alloc(RObject::Altrep(Rc::new(WrongTypeProvider)));

        assert_eq!(
            heap.materialize_altrep(id),
            Err(AltrepMaterializeError::InvalidMaterialization)
        );
        assert!(matches!(heap.object(id), Some(RObject::Altrep(_))));
        assert_eq!(heap.payload_bytes(), 0);
    }
}
