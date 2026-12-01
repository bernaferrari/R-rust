#![forbid(unsafe_code)]
//! Non-moving mark-and-sweep collection over the direct heap.
//!
//! Marking traces the object graph through one exhaustive `match` in
//! [`RObject::trace_edges`] — no pointer re-derivation anywhere. Weak
//! references are resolved in a fixpoint pass after the strong mark; dead
//! keys queue their finalizers for the runtime to invoke after collection.

use crate::heap::{Heap, SlotState};
use crate::id::ValueId;
use crate::object::RObject;

/// What the collector discovered, handed back for the runtime to act on.
#[derive(Debug, Default)]
pub struct GcOutcome {
    pub collected: usize,
    pub surviving: usize,
    /// `(weakref, finalizer)` pairs whose keys died this cycle. The runtime
    /// invokes the finalizer closures after collection completes.
    pub pending_finalizers: Vec<(ValueId, ValueId)>,
}

/// One extra root set the host session injects (e.g. its environment chain
/// heads and evaluation state) alongside the unified root machinery.
pub struct RootSet<'a> {
    pub stack: &'a crate::roots::RootStack,
    pub table: &'a crate::roots::RootTable,
    pub extra: &'a [ValueId],
}

/// Run a full mark-and-sweep collection.
pub fn collect(heap: &mut Heap, roots: &RootSet<'_>) -> GcOutcome {
    // ---------- strong mark ----------
    let mut worklist: Vec<ValueId> = Vec::new();
    // The heap carries two root authorities of its own: the evaluator's
    // scoped frames (empty only at true statement boundaries) and the
    // host-retained handle table. RootSet remains for external callers and
    // boundary-specific additions; neither may replace these intrinsic
    // roots or mid-evaluation collection would free the runtime itself.
    worklist.extend(heap.eval_roots.roots());
    worklist.extend(heap.retained_roots.roots());
    heap.extend_intrinsic_roots(&mut worklist);
    worklist.extend(roots.stack.roots());
    worklist.extend(roots.table.roots());
    worklist.extend(roots.extra.iter().copied());

    let mut scratch: Vec<ValueId> = Vec::new();
    while let Some(id) = worklist.pop() {
        if id.is_sentinel() {
            continue;
        }
        let marked = match heap.get_mut(id) {
            Some(slot) => {
                if slot.gc_mark {
                    continue;
                }
                slot.gc_mark = true;
                true
            }
            None => false,
        };
        if !marked {
            continue;
        }
        // Collect edges without holding the mutable borrow.
        if let Some(slot) = heap.get(id) {
            scratch.clear();
            if slot.attrib != ValueId::NIL {
                scratch.push(slot.attrib);
            }
            slot.body.trace_edges(&mut scratch);
            worklist.extend(scratch.iter().copied());
        }
    }

    // ---------- weak-reference fixpoint ----------
    // A weakref's value becomes strongly reachable when its key is reachable.
    // Iterate because values can themselves hold keys of other weakrefs.
    loop {
        let mut progress = false;
        let weakrefs: Vec<(ValueId, ValueId, ValueId)> = heap
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, state)| {
                if let SlotState::Occupied(slot) = state
                    && slot.gc_mark
                    && let RObject::WeakRef { key, value, .. } = &slot.body
                {
                    return Some((ValueId::new(index as u32, slot.generation), *key, *value));
                }
                None
            })
            .collect();
        for (_, key, value) in weakrefs {
            let key_live = key.is_sentinel() || heap.get(key).map(|s| s.gc_mark).unwrap_or(false);
            if key_live
                && let Some(slot) = heap.get_mut(value)
                && !slot.gc_mark
            {
                slot.gc_mark = true;
                progress = true;
                // Trace the newly-marked value's own edges.
                if let Some(slot) = heap.get(value) {
                    scratch.clear();
                    if slot.attrib != ValueId::NIL {
                        scratch.push(slot.attrib);
                    }
                    slot.body.trace_edges(&mut scratch);
                    worklist.extend(scratch.iter().copied());
                    while let Some(id) = worklist.pop() {
                        mark_deep(heap, id, &mut worklist, &mut scratch);
                    }
                }
            }
        }
        if !progress {
            break;
        }
    }

    // ---------- finalizer discovery ----------
    // GNU scans its weakref chain in newest-registration-first order. A
    // dead key with an R finalizer is kept through this sweep so the
    // statement-boundary drain can pass exactly that object to the closure;
    // merely recording the handle would otherwise name a slot the sweep was
    // about to reuse. The weakref's finalizer edge is cleared here, before
    // any user code can run, making exactly-once execution independent of
    // how long the drain is deferred. `on_exit` does not suppress ordinary
    // death finalization — GNU 4.6.2 runs those finalizers at collection as
    // well; the flag only additionally marks still-live keys at session exit.
    let mut finalizing = Vec::new();
    for (weakref, _) in heap.registered_weakrefs_newest_first() {
        let Some(slot) = heap.get(weakref) else {
            continue;
        };
        if !slot.gc_mark {
            continue;
        }
        let RObject::WeakRef { key, finalizer, .. } = &slot.body else {
            continue;
        };
        if *key == ValueId::NIL {
            continue;
        }
        let key_live = key.is_sentinel() || heap.get(*key).map(|s| s.gc_mark).unwrap_or(false);
        if !key_live {
            finalizing.push((weakref, *key, *finalizer));
        }
    }

    let mut pending_finalizers = Vec::new();
    for (weakref, key, finalizer) in finalizing {
        if finalizer == ValueId::NIL {
            // A pure weak reference has no finalizer obligation. Once the
            // key dies the registration itself is complete; clearing the
            // key lets the registration shell die at the next collection.
            if let Some(RObject::WeakRef {
                key: weakref_key,
                value,
                finalizer: weakref_finalizer,
                ..
            }) = heap.object_mut(weakref)
            {
                *weakref_key = ValueId::NIL;
                *value = ValueId::NIL;
                *weakref_finalizer = ValueId::NIL;
            }
            heap.release_weakref_registration(weakref);
            continue;
        }

        // Resurrect the key for the finalizer call only after all dead-key
        // discovery is complete. This mirrors GNU's post-check weakref
        // chain forwarding: the temporary mark does not participate in the
        // weak-value fixpoint, but the key object remains valid until the
        // boundary drain protects and invokes with it.
        let mut resurrection_worklist = vec![key];
        while let Some(id) = resurrection_worklist.pop() {
            mark_deep(heap, id, &mut resurrection_worklist, &mut scratch);
        }
        if let Some(RObject::WeakRef {
            value,
            finalizer: weakref_finalizer,
            ..
        }) = heap.object_mut(weakref)
        {
            *value = ValueId::NIL;
            *weakref_finalizer = ValueId::NIL;
        }
        pending_finalizers.push((weakref, finalizer));
    }

    // ---------- sweep ----------
    let mut collected = 0usize;
    let mut surviving = 0usize;
    // Freed payload accumulates outside the loop — the slot borrow and the
    // heap-wide accounting can't overlap, and one subtraction after the
    // walk is the same measure either way.
    let mut freed_payload = 0usize;
    let mut swept_weakrefs = Vec::new();
    for index in 0..heap.slots.len() {
        let state = &mut heap.slots[index];
        if let SlotState::Occupied(slot) = state {
            if slot.gc_mark {
                slot.gc_mark = false;
                surviving += 1;
            } else {
                let generation = slot.generation;
                if matches!(slot.body, RObject::WeakRef { .. }) {
                    swept_weakrefs.push(ValueId::new(index as u32, generation));
                }
                freed_payload += crate::heap::payload_estimate(&slot.body);
                *state = SlotState::Free {
                    generation,
                    next_free: heap.free_head,
                };
                heap.free_head = Some(index as u32);
                heap.dec_live();
                collected += 1;
            }
        }
    }
    for weakref in swept_weakrefs {
        heap.release_weakref_registration(weakref);
    }
    heap.dec_payload(freed_payload);
    heap.note_collection(surviving);

    GcOutcome {
        collected,
        surviving,
        pending_finalizers,
    }
}

/// Iterative deep-mark helper shared by the strong pass and the weakref
/// fixpoint; bounded by the heap size since marks are idempotent.
fn mark_deep(
    heap: &mut Heap,
    id: ValueId,
    worklist: &mut Vec<ValueId>,
    scratch: &mut Vec<ValueId>,
) {
    if id.is_sentinel() {
        return;
    }
    let newly = match heap.get_mut(id) {
        Some(slot) => {
            if slot.gc_mark {
                false
            } else {
                slot.gc_mark = true;
                true
            }
        }
        None => false,
    };
    if !newly {
        return;
    }
    if let Some(slot) = heap.get(id) {
        scratch.clear();
        if slot.attrib != ValueId::NIL {
            scratch.push(slot.attrib);
        }
        slot.body.trace_edges(scratch);
        worklist.extend(scratch.iter().copied());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roots::{RootStack, RootTable};

    fn fixture(heap: &Heap) -> (RootStack, RootTable, Vec<ValueId>) {
        let _ = heap;
        (RootStack::new(), RootTable::new(), Vec::new())
    }

    #[test]
    fn unrooted_objects_are_collected_rooted_survive() {
        let mut heap = Heap::new();
        let rooted = heap.alloc(RObject::Real(vec![1.0]));
        let garbage = heap.alloc(RObject::Real(vec![2.0]));
        let (stack, table, extra) = fixture(&heap);
        let frame = stack.frame();
        frame.protect(rooted);
        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            },
        );
        assert_eq!(outcome.collected, 1);
        assert!(heap.is_live(rooted));
        assert!(!heap.is_live(garbage));
        drop(frame);
    }

    #[test]
    fn stale_handles_fail_after_slot_reuse() {
        let mut heap = Heap::new();
        let garbage = heap.alloc(RObject::Real(vec![1.0]));
        let (stack, table, extra) = fixture(&heap);
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            },
        );
        assert!(!heap.is_live(garbage));
        // Reallocate — the slot is reused with a bumped generation.
        let fresh = heap.alloc(RObject::Real(vec![9.0]));
        assert!(heap.is_live(fresh));
        assert!(!heap.is_live(garbage), "stale handle must stay invalid");
        assert_ne!(garbage, fresh);
    }

    #[test]
    fn cyclic_garbage_is_collected() {
        let mut heap = Heap::new();
        // Two pairlist cells pointing at each other — pure cycle, no roots.
        let a = heap.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let b = heap.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(a) {
            *cdr = b;
        }
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(b) {
            *cdr = a;
        }
        let (stack, table, extra) = fixture(&heap);
        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            },
        );
        assert_eq!(outcome.collected, 2, "mark-sweep collects cycles");
    }

    #[test]
    fn rooted_cycles_survive_through_their_edges() {
        let mut heap = Heap::new();
        let a = heap.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let b = heap.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(a) {
            *cdr = b;
        }
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(b) {
            *cdr = a;
        }
        let (stack, table, extra) = fixture(&heap);
        let frame = stack.frame();
        frame.protect(a);
        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            },
        );
        assert_eq!(outcome.collected, 0);
        assert!(heap.is_live(a) && heap.is_live(b));
    }

    fn collect_empty(heap: &mut Heap) -> GcOutcome {
        let stack = RootStack::new();
        let table = RootTable::new();
        collect(
            heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        )
    }

    #[test]
    fn registered_weakref_survives_without_ordinary_object_root() {
        let mut heap = Heap::new();
        let key = heap.alloc(RObject::Real(vec![1.0]));
        let value = heap.alloc(RObject::Real(vec![2.0]));
        let finalizer = heap.alloc(RObject::Real(vec![3.0]));
        let weakref = heap.alloc(RObject::WeakRef {
            key,
            value,
            finalizer,
            on_exit: false,
        });
        // Only the key is ordinarily rooted. Registration itself keeps the
        // weakref shell alive exactly as GNU's global weakref chain, and the
        // live key keeps the weak value through the fixpoint.
        let stack = RootStack::new();
        let table = RootTable::new();
        let frame = stack.frame();
        frame.protect(key);
        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
        drop(frame);
        assert!(outcome.pending_finalizers.is_empty());
        assert!(heap.is_live(weakref));
        assert!(heap.is_live(value));
        assert!(heap.is_live(finalizer));
    }

    #[test]
    fn dead_key_is_resurrected_and_finalizer_is_exactly_once() {
        let mut heap = Heap::new();
        let key = heap.alloc(RObject::Real(vec![1.0]));
        let finalizer = heap.alloc(RObject::Real(vec![2.0]));
        let weakref = heap.alloc(RObject::WeakRef {
            key,
            value: ValueId::NIL,
            finalizer,
            on_exit: false,
        });

        let outcome = collect_empty(&mut heap);
        assert_eq!(outcome.pending_finalizers, vec![(weakref, finalizer)]);
        assert!(
            heap.is_live(key),
            "key must survive until the boundary drain"
        );
        assert!(heap.is_live(finalizer));
        match heap.object(weakref) {
            Some(RObject::WeakRef {
                key: retained_key,
                value,
                finalizer: disarmed,
                ..
            }) => {
                assert_eq!(*retained_key, key);
                assert_eq!(*value, ValueId::NIL);
                assert_eq!(
                    *disarmed,
                    ValueId::NIL,
                    "finalizer edge disarms at discovery"
                );
            }
            other => panic!("expected weakref, got {other:?}"),
        }

        // Once the outcome enters the heap-owned queue, the queue itself is
        // the root authority. A later collection before the statement drain
        // must neither lose the closure/key nor queue the same finalizer again.
        heap.pending_finalizers.extend(outcome.pending_finalizers);
        let second = collect_empty(&mut heap);
        assert!(second.pending_finalizers.is_empty());
        assert!(heap.is_live(key));
        assert!(heap.is_live(finalizer));
        assert!(heap.is_live(weakref));
    }

    #[test]
    fn finalizers_scan_newest_registration_first_and_onexit_does_not_suppress() {
        let mut heap = Heap::new();
        let key1 = heap.alloc(RObject::Real(vec![1.0]));
        let key2 = heap.alloc(RObject::Real(vec![2.0]));
        let f1_first = heap.alloc(RObject::Real(vec![11.0]));
        let f1_second = heap.alloc(RObject::Real(vec![12.0]));
        let f2 = heap.alloc(RObject::Real(vec![20.0]));
        let w1_first = heap.alloc(RObject::WeakRef {
            key: key1,
            value: ValueId::NIL,
            finalizer: f1_first,
            on_exit: false,
        });
        let w1_second = heap.alloc(RObject::WeakRef {
            key: key1,
            value: ValueId::NIL,
            finalizer: f1_second,
            on_exit: false,
        });
        // GNU 4.6.2 evidence: onexit=TRUE does not suppress finalization
        // when the key dies; it only additionally marks still-live keys for
        // session-exit finalization.
        let w2 = heap.alloc(RObject::WeakRef {
            key: key2,
            value: ValueId::NIL,
            finalizer: f2,
            on_exit: true,
        });

        let outcome = collect_empty(&mut heap);
        assert_eq!(
            outcome.pending_finalizers,
            vec![(w2, f2), (w1_second, f1_second), (w1_first, f1_first)],
            "GNU's weakref chain is newest-registration first"
        );
    }

    #[test]
    fn pure_weak_reference_dies_after_key_without_finalizing() {
        let mut heap = Heap::new();
        let key = heap.alloc(RObject::Real(vec![1.0]));
        let weakref = heap.alloc(RObject::WeakRef {
            key,
            value: ValueId::NIL,
            finalizer: ValueId::NIL,
            on_exit: false,
        });
        let outcome = collect_empty(&mut heap);
        assert!(outcome.pending_finalizers.is_empty());
        assert!(!heap.is_live(key));
        match heap.object(weakref) {
            Some(RObject::WeakRef { key, .. }) => assert_eq!(*key, ValueId::NIL),
            other => panic!("expected weakref shell for one collection, got {other:?}"),
        }
    }
}
