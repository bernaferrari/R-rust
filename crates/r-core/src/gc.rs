#![forbid(unsafe_code)]
//! Non-moving mark-and-sweep collection over the direct heap.
//!
//! Marking traces the object graph through one exhaustive `match` in
//! [`RObject::trace_edges`] — no pointer re-derivation anywhere. Weak
//! references are resolved in a fixpoint pass after the strong mark; dead
//! keys queue their finalizers for the runtime to invoke after collection.

use std::collections::{HashMap, HashSet};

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

/// Strong reachability from the package roots. Every
/// cached edge lives in a slot that can only change through mutable heap
/// access, which invalidates this snapshot. Dynamic edge sources are
/// roots for the ordinary trace each time.
#[derive(Debug)]
pub(crate) struct PackageReachability {
    roots: Vec<ValueId>,
    base: Option<ValueId>,
    marks: Vec<u32>,
    // Bits proven live by the same snapshot, in occupancy block order.
    live_blocks: Vec<u64>,
    frontier: HashSet<ValueId>,
}

impl PackageReachability {
    pub(crate) fn contains(&self, id: ValueId) -> bool {
        is_marked(&self.marks, id)
    }

    fn extend(heap: &mut Heap, marks: &mut [u32], worklist: &mut Vec<ValueId>) {
        let mut roots = Vec::new();
        heap.packages.extend_gc_roots(&mut roots);
        // A package entry can alias the global environment. Treat it as
        // a dynamic root in either case.
        roots.retain(|&id| Some(id) != heap.packages.global_env_id);
        let base = heap.packages.base_env_id;
        if let Some((env, sym)) = heap.arena.last_value_binding
            && Some(env) == base
            && let Some(binding) = crate::env::lookup_in_frame(heap, env, sym)
        {
            worklist.push(binding.value);
        }

        if roots.is_empty() {
            marks.fill(0);
            heap.arena.package_reachability = None;
            return;
        }

        if let Some(cache) = &heap.arena.package_reachability
            && cache.base == base
            && cache.roots == roots
        {
            marks[..cache.marks.len()].copy_from_slice(&cache.marks);
            marks[cache.marks.len()..].fill(0);
            worklist.extend(cache.frontier.iter().copied());
            return;
        }

        marks.fill(0);
        let anchors: HashSet<_> = roots.iter().copied().collect();
        let mut frontier = HashSet::new();
        let mut package_worklist = roots.clone();
        mark_reachable(
            heap,
            marks,
            &mut package_worklist,
            &mut Vec::new(),
            |id, body| {
                let dynamic = match body {
                    // Other environments include the global frame and user
                    // environments saved in package objects.
                    RObject::Environment { .. } => !anchors.contains(&id),
                    // Weak reachability depends on the entire graph. Providers
                    // may change edges through shared interior state.
                    RObject::WeakRef { .. } | RObject::Altrep(_) | RObject::External(_) => true,
                    RObject::Nil
                    | RObject::Symbol { .. }
                    | RObject::Pairlist { .. }
                    | RObject::Language { .. }
                    | RObject::Closure { .. }
                    | RObject::Promise { .. }
                    | RObject::Primitive(_)
                    | RObject::Logical(_)
                    | RObject::Integer(_)
                    | RObject::Real(_)
                    | RObject::Complex(_)
                    | RObject::String(_)
                    | RObject::Raw(_)
                    | RObject::List(_)
                    | RObject::Expression(_)
                    | RObject::Bytecode(_)
                    | RObject::S4Object => false,
                };
                if dynamic {
                    frontier.insert(id);
                }
                dynamic
            },
        );
        worklist.extend(frontier.iter().copied());
        let len = marks
            .iter()
            .rposition(|&mark| mark != 0)
            .map_or(0, |i| i + 1);
        heap.arena.package_reachability = Some(Self {
            roots,
            base,
            marks: marks[..len].to_vec(),
            live_blocks: marks[..len]
                .chunks(64)
                .map(|chunk| {
                    chunk
                        .iter()
                        .enumerate()
                        .fold(0, |mask, (bit, &mark)| mask | (u64::from(mark != 0) << bit))
                })
                .collect(),
            frontier,
        });
    }
}

/// A replacement may reuse a detached array only if no reachable edge
/// still observes it. Include the assignment's invisible result, held
/// by the caller until the primitive returns. This is a read-only trace:
/// no sweeping or finalization, and no changes to evaluation roots.
pub(crate) fn detached_after_assignment(heap: &mut Heap, old: ValueId, result: ValueId) -> bool {
    detached_except(heap, old, result, None)
}

/// Check reachability as if one binding had already been replaced.
/// The live environment is never modified while tracing.
pub(crate) fn detached_except(
    heap: &mut Heap,
    old: ValueId,
    result: ValueId,
    except: Option<(ValueId, crate::intern::SymId)>,
) -> bool {
    let mut marks = std::mem::take(&mut heap.arena.marks);
    marks.fill(0);
    let detached = (|| {
        let mut worklist = vec![result];
        heap.extend_intrinsic_roots(&mut worklist);
        PackageReachability::extend(heap, &mut marks, &mut worklist);
        if let Some((env, sym)) = except {
            let Some(slot) = heap.get(env) else {
                return false;
            };
            let RObject::Environment { frame, enclos } = &slot.body else {
                return false;
            };
            let Some(index) = env.slot_index() else {
                return false;
            };
            if Some(env) != heap.packages.global_env_id || marks[index] != 0 {
                return false;
            }
            marks[index] = env.generation();
            frame.trace_except(sym, &mut worklist);
            worklist.extend([*enclos, slot.attrib]);
        }
        let mut weak_edges = Vec::new();
        mark_reachable(heap, &mut marks, &mut worklist, &mut weak_edges, |_, _| {
            false
        });
        // Conservatively retain both sides of weak references, even when
        // their keys might otherwise be collected in the next GC cycle.
        while let Some((key, value)) = weak_edges.pop() {
            worklist.extend([key, value]);
            mark_reachable(heap, &mut marks, &mut worklist, &mut weak_edges, |_, _| {
                false
            });
        }
        !is_marked(&marks, old)
    })();
    heap.arena.marks = marks;
    detached
}

/// Run a full mark-and-sweep collection.
pub fn collect(heap: &mut Heap, roots: &RootSet<'_>) -> GcOutcome {
    let started = heap.arena.gc_timing.then(web_time::Instant::now);
    // ---------- strong mark ----------
    let mut worklist: Vec<ValueId> = Vec::new();
    heap.extend_intrinsic_roots(&mut worklist);
    roots.stack.extend_roots(&mut worklist);
    worklist.extend(roots.table.roots());
    worklist.extend(roots.extra.iter().copied());

    // Keep marks contiguous. Duplicate edges can be rejected without reading
    // the much larger object slots, and the sweep can skip intact objects.
    let mut marks = std::mem::take(&mut heap.arena.marks);
    PackageReachability::extend(heap, &mut marks, &mut worklist);
    let mut weak_edges = Vec::new();
    mark_reachable(heap, &mut marks, &mut worklist, &mut weak_edges, |_, _| {
        false
    });

    // ---------- weak-reference fixpoint (linear in V + E + W) ----------
    // A weakref's value becomes strongly reachable when its key is reachable.
    // Only reachable weakrefs participate. Defer edges whose keys are not yet
    // marked and wake them once their key becomes marked so each edge is
    // inspected at most once instead of rescanning all weakrefs per round.
    if !weak_edges.is_empty() {
        let mut waiting: HashMap<ValueId, Vec<ValueId>> = HashMap::new();
        while !weak_edges.is_empty() || !worklist.is_empty() {
            for (key, value) in weak_edges.drain(..) {
                let key_live = key.is_sentinel() || is_marked(&marks, key);
                if key_live {
                    if !is_marked(&marks, value) && heap.get(value).is_some() {
                        worklist.push(value);
                    }
                } else if !is_marked(&marks, value) && heap.get(value).is_some() {
                    waiting.entry(key).or_default().push(value);
                }
            }
            mark_reachable_waking(
                heap,
                &mut marks,
                &mut worklist,
                &mut weak_edges,
                &mut waiting,
            );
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
        if !is_marked(&marks, weakref) {
            continue;
        }
        let RObject::WeakRef { key, finalizer, .. } = &slot.body else {
            continue;
        };
        if *key == ValueId::NIL {
            continue;
        }
        let key_live = key.is_sentinel() || is_marked(&marks, *key);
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
        worklist.push(key);
        mark_reachable(heap, &mut marks, &mut worklist, &mut weak_edges, |_, _| {
            false
        });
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
    // The original graph is still available even for a dead weak key.
    heap.sweep_constants(|id| is_marked(&marks, id));
    heap.retain_sequence_sums(|id| is_marked(&marks, id));
    heap.retain_canonical_symbols(|id| is_marked(&marks, id));
    // A dead closure releases its bytecode in the same round exactly as
    // GNU's lost body edge arranges; the association itself leaves the
    // table so a reused slot can never shadow-compile an unrelated object.
    heap.retain_compiled_bodies(|id| is_marked(&marks, id));
    let mut collected = 0usize;
    // Freed payload accumulates outside the loop — the slot borrow and the
    // heap-wide accounting can't overlap, and one subtraction after the
    // walk is the same measure either way.
    let mut freed_payload = 0usize;
    let mut swept_weakrefs = Vec::new();
    heap.arena.marks = marks;
    heap.settle_storage();
    // Keep ascending sweep order (and hence the same free list). Empty
    // blocks cost one bitmap read. Fully live blocks need only the compact
    // mark table, not a walk over 64 large SlotState values.
    for block in 0..heap.arena.marks.len().div_ceil(64) {
        let mut occupied = heap.arena.slots.occupied_block(block);
        // Package slots cannot need sweeping until the cache is
        // invalidated. This also skips live slots in partially full blocks.
        if let Some(cache) = &heap.arena.package_reachability
            && let Some(live) = cache.live_blocks.get(block)
        {
            occupied &= !live;
        }
        let start = block * 64;
        if occupied == 0
            || (occupied == u64::MAX && !heap.arena.marks[start..start + 64].contains(&0))
        {
            continue;
        }
        while occupied != 0 {
            let index = start + occupied.trailing_zeros() as usize;
            occupied &= occupied - 1;
            if heap.arena.marks[index] != 0 {
                continue;
            }
            let state = &mut heap.arena.slots[index];
            let SlotState::Occupied(slot) = state else {
                unreachable!("occupied slot points at free list");
            };
            let generation = slot.generation;
            if matches!(slot.body, RObject::WeakRef { .. }) {
                swept_weakrefs.push(ValueId::new(index as u32, generation));
            }
            freed_payload += crate::heap::payload_estimate(&slot.body);
            heap.arena.padding -= crate::heap::spare(&slot.body);
            // A slot at its final generation stays vacant permanently.
            // Keep it off the free list so allocation admission accounts
            // for any new page needed after the last reusable slot.
            let next_free = if generation == u32::MAX {
                None
            } else {
                heap.arena.free_head.replace(index as u32)
            };
            *state = SlotState::Free {
                generation,
                next_free,
            };
            heap.arena.slots.set_occupied(index, false);
            heap.arena.atomic_leaf_generations[index] = 0;
            heap.dec_live();
            collected += 1;
        }
    }
    for weakref in swept_weakrefs {
        heap.release_weakref_registration(weakref);
    }
    heap.dec_payload(freed_payload);
    crate::eval::jit::after_sweep(heap);
    let surviving = heap.live_count();
    heap.note_collection(surviving);
    if let Some(started) = started {
        heap.arena.gc_elapsed += started.elapsed();
        heap.arena.gc_timed_collections += 1;
    }

    GcOutcome {
        collected,
        surviving,
        pending_finalizers,
    }
}

/// A nonzero mark is the generation of the live object visited in this
/// collection. A mark on a reused slot does not keep an old weak key alive.
fn is_marked(marks: &[u32], id: ValueId) -> bool {
    id.generation() != 0
        && id
            .slot_index()
            .and_then(|index| marks.get(index))
            .is_some_and(|&generation| generation == id.generation())
}

fn mark_reachable_inner(
    heap: &Heap,
    marks: &mut [u32],
    worklist: &mut Vec<ValueId>,
    weak_edges: &mut Vec<(ValueId, ValueId)>,
    mut waiting: Option<&mut HashMap<ValueId, Vec<ValueId>>>,
    mut defer: impl FnMut(ValueId, &RObject) -> bool,
) {
    let mut newly_marked = Vec::new();
    while let Some(id) = worklist.pop() {
        let Some(mark) = id.slot_index().and_then(|index| marks.get_mut(index)) else {
            continue;
        };
        if *mark != 0 {
            // A matching generation was already traced. Other generations
            // attached to this index are stale for the entire collection.
            continue;
        }
        let Some(slot) = heap.get(id) else {
            continue;
        };
        if defer(id, &slot.body) {
            continue;
        }
        *mark = id.generation();
        if let Some(waiting) = waiting.as_deref_mut()
            && let Some(woken) = waiting.remove(&id)
        {
            worklist.extend(woken);
        }
        if slot.attrib != ValueId::NIL {
            worklist.push(slot.attrib);
        }
        if let RObject::WeakRef { key, value, .. } = &slot.body {
            weak_edges.push((*key, *value));
        }
        match &slot.body {
            RObject::Environment { frame, enclos } if Some(id) == heap.packages.base_env_id => {
                if let Some((base, sym)) = heap.arena.last_value_binding
                    && base == id
                {
                    frame.trace_except(sym, worklist);
                    worklist.push(*enclos);
                } else {
                    slot.body.trace_edges(worklist);
                }
            }
            // A compiled body is a strong edge of its closure. Following it
            // here also includes constant pools in the package snapshot and
            // in traces started by weak values or resurrected finalizer keys.
            RObject::Closure { .. } => {
                slot.body.trace_edges(worklist);
                if let Some(code) = heap.compiled_body(id) {
                    worklist.push(code);
                }
            }
            // Plain atomic children have no edges to enqueue. The packed
            // generation table lets large lists mark them without loading
            // their slots. Other children take the ordinary trace path.
            RObject::List(items) | RObject::Expression(items) => {
                for &item in items {
                    let Some(index) = item.slot_index() else {
                        continue;
                    };
                    let Some(mark) = marks.get_mut(index) else {
                        continue;
                    };
                    let generation = heap.arena.atomic_leaf_generations[index];
                    if generation != 0 && generation == item.generation() {
                        if *mark == 0 {
                            *mark = generation;
                            if waiting.is_some() {
                                newly_marked.push(item);
                            }
                        }
                    } else if *mark == 0 {
                        worklist.push(item);
                    }
                }
                if let Some(waiting) = waiting.as_deref_mut() {
                    for child in newly_marked.drain(..) {
                        if let Some(woken) = waiting.remove(&child) {
                            worklist.extend(woken);
                        }
                    }
                }
            }
            body => body.trace_edges(worklist),
        }
    }
}

fn mark_reachable_waking(
    heap: &Heap,
    marks: &mut [u32],
    worklist: &mut Vec<ValueId>,
    weak_edges: &mut Vec<(ValueId, ValueId)>,
    waiting: &mut HashMap<ValueId, Vec<ValueId>>,
) {
    mark_reachable_inner(heap, marks, worklist, weak_edges, Some(waiting), |_, _| {
        false
    });
}

/// Drain strong edges with generation-checked access. Save weak edges at
/// discovery so the fixpoint does not have to scan the arena.
fn mark_reachable(
    heap: &Heap,
    marks: &mut [u32],
    worklist: &mut Vec<ValueId>,
    weak_edges: &mut Vec<(ValueId, ValueId)>,
    defer: impl FnMut(ValueId, &RObject) -> bool,
) {
    mark_reachable_inner(heap, marks, worklist, weak_edges, None, defer);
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
    fn full_collection_preserves_protected_integer_at_node_cap() {
        let mut heap = Heap::new();
        let baseline = heap.live_count();
        heap.limits.node_cap = Some(baseline + 1);
        let id = heap.alloc(RObject::Integer(vec![99]));
        let (stack, table, extra) = fixture(&heap);
        let frame = stack.frame();
        frame.protect(id);
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &extra,
        };
        assert_eq!(collect(&mut heap, &roots).collected, 0);
        assert_eq!(heap.live_count(), baseline + 1);
        assert!(!heap.limits.node_cap_tripped);
        assert!(matches!(&heap.get(id).unwrap().body, RObject::Integer(v) if v == &[99]));
        drop(frame);
        assert_eq!(collect(&mut heap, &roots).collected, 1);
        assert!(!heap.is_live(id));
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
    fn sparse_sweeps_preserve_live_slots_and_revisit_reused_ones() {
        let mut heap = Heap::new();
        let (stack, table, _) = fixture(&heap);
        let ids: Vec<_> = (0..1_031)
            .map(|i| heap.alloc(RObject::Integer(vec![i])))
            .collect();
        // Include full and partial blocks, an empty page and boundaries.
        let keep: Vec<_> = (0..128).chain([511, 1024, 1030]).map(|i| ids[i]).collect();
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &keep,
        };
        let freed = ids.len() - keep.len();
        assert_eq!(collect(&mut heap, &roots).collected, freed);
        assert_eq!(collect(&mut heap, &roots).collected, 0);
        let reused: Vec<_> = (0..freed)
            .map(|_| heap.alloc(RObject::Real(vec![1.0])))
            .collect();
        assert!(
            reused
                .windows(2)
                .all(|v| v[0].slot_index() > v[1].slot_index())
        );
        assert!(ids.iter().all(|id| heap.is_live(*id) == keep.contains(id)));
        let survivors: Vec<_> = reused.iter().step_by(63).copied().collect();
        let roots = RootSet {
            extra: &survivors,
            ..roots
        };
        assert_eq!(
            collect(&mut heap, &roots).collected,
            ids.len() - survivors.len()
        );
        assert!(keep.iter().all(|&id| !heap.is_live(id)));
        assert!(
            reused
                .iter()
                .all(|id| heap.is_live(*id) == survivors.contains(id))
        );
        assert_eq!(collect(&mut heap, &roots).collected, 0);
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
    fn exhausted_heap_generation_retires_only_its_own_slot() {
        let mut heap = Heap::new();
        let first = heap.alloc(RObject::Raw(vec![1]));
        let index = first.slot_index().unwrap();
        // Exercise the last reuse without waiting for billions of rounds.
        heap.get_mut(first).unwrap().generation = u32::MAX - 1;
        assert_eq!(collect_empty(&mut heap).collected, 1);
        let last = heap.alloc(RObject::Raw(vec![2]));
        assert_eq!(last.slot_index(), Some(index));
        assert_eq!(last.generation(), u32::MAX);
        assert_eq!(heap.arena.atomic_leaf_generations[index], u32::MAX);

        let neighbor = heap.alloc(RObject::Raw(vec![3]));
        let token = heap.arena.retained_roots.register(last);
        assert_eq!(collect_empty(&mut heap).collected, 1);
        assert!(heap.is_live(last));
        heap.arena.retained_roots.release(token);
        assert_eq!(collect_empty(&mut heap).collected, 1);
        assert_eq!(heap.arena.atomic_leaf_generations[index], 0);
        assert_eq!(
            heap.arena.slots.occupied_block(index / 64) & (1 << (index % 64)),
            0
        );
        assert_eq!(heap.live_count(), 0);
        assert_eq!(heap.live_objects().count(), 0);
        assert_eq!(collect_empty(&mut heap).collected, 0);
        let reused = heap.alloc(RObject::Raw(vec![4]));
        let fresh = heap.alloc(RObject::Raw(vec![5]));
        assert_eq!(reused.slot_index(), neighbor.slot_index());
        assert_ne!(fresh.slot_index(), Some(index));
        assert_ne!(fresh.slot_index(), reused.slot_index());
        for stale in [first, last, neighbor] {
            assert!(heap.get(stale).is_none());
            assert!(heap.get_mut(stale).is_none());
        }
        assert_eq!(collect_empty(&mut heap).collected, 2);
    }

    #[test]
    fn malformed_edges_cannot_access_or_retain_a_reused_slot() {
        let mut heap = Heap::new();
        let stale = heap.alloc(RObject::Raw(vec![1]));
        let (stack, table, _) = fixture(&heap);
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &[],
        };
        assert_eq!(collect(&mut heap, &roots).collected, 1);
        assert!(heap.object_mut(stale).is_none());

        let fresh = heap.alloc(RObject::S4Object);
        assert_eq!(stale.slot_index(), fresh.slot_index());
        let index = fresh.slot_index().unwrap() as u32;
        let edges = [
            stale,
            ValueId::new(index, 0),
            ValueId::new(index, u32::MAX),
            ValueId::new(u32::MAX - 1, fresh.generation()),
            ValueId::NIL,
        ];
        for edge in edges {
            assert!(heap.object(edge).is_none());
            assert!(heap.object_mut(edge).is_none());
        }
        assert!(matches!(heap.object(fresh), Some(RObject::S4Object)));
        let parent = heap.alloc(RObject::List(edges.to_vec()));
        let outcome = collect(
            &mut heap,
            &RootSet {
                extra: &[parent],
                ..roots
            },
        );
        assert_eq!(outcome.collected, 1);
        assert!(heap.is_live(parent));
        assert!(!heap.is_live(fresh));
    }

    #[test]
    fn list_children_keep_attributes_added_after_allocation() {
        let mut heap = Heap::new();
        let child = heap.alloc(RObject::Integer(vec![1]));
        let list = heap.alloc(RObject::List(vec![child]));
        let stack = RootStack::new();
        let table = RootTable::new();
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &[list],
        };
        assert_eq!(collect(&mut heap, &roots).surviving, 2);

        let attr_value = heap.alloc(RObject::String(Vec::new()));
        let attribute = heap.alloc(RObject::Pairlist {
            car: attr_value,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        heap.get_mut(child).unwrap().attrib = attribute;
        assert_eq!(collect(&mut heap, &roots).surviving, 4);
        assert!(heap.is_live(attr_value));
    }

    #[test]
    fn stale_list_child_cannot_mark_reused_atomic_slot() {
        let mut heap = Heap::new();
        let list = heap.alloc(RObject::List(Vec::new()));
        let stale = heap.alloc(RObject::Real(vec![1.0]));
        let stack = RootStack::new();
        let table = RootTable::new();
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &[list],
        };
        assert_eq!(collect(&mut heap, &roots).collected, 1);
        let fresh = heap.alloc(RObject::Real(vec![2.0]));
        assert_eq!(stale.slot_index(), fresh.slot_index());
        let Some(RObject::List(items)) = heap.object_mut(list) else {
            panic!("rooted list must be live");
        };
        items.push(stale);
        assert_eq!(collect(&mut heap, &roots).collected, 1);
        assert!(!heap.is_live(fresh));
    }

    #[test]
    fn last_value_survives_cache_hits_and_releases_only_its_own_edge() {
        let mut heap = Heap::new();
        let base = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        heap.packages.base_env_id = Some(base);
        let mut interner = crate::intern::SymbolInterner::new();
        let shared = heap.alloc(RObject::Integer(vec![1]));
        crate::env::define(&mut heap, base, interner.intern_symbol("keep"), shared).unwrap();
        heap.set_last_value(&mut interner, shared);
        collect_empty(&mut heap);

        let child = heap.alloc(RObject::Integer(vec![2]));
        let temporary = heap.alloc(RObject::List(vec![child]));
        heap.set_last_value(&mut interner, temporary);
        assert!(heap.arena.package_reachability.is_some());
        collect_empty(&mut heap);
        assert!(heap.is_live(temporary) && heap.is_live(child) && heap.is_live(shared));

        // Rebuild the snapshot while .Last.value is the only owner.
        heap.arena.package_reachability = None;
        collect_empty(&mut heap);
        heap.set_last_value(&mut interner, ValueId::NIL);
        collect_empty(&mut heap);
        assert!(!heap.is_live(temporary) && !heap.is_live(child));
        assert!(heap.is_live(shared));
    }

    #[test]
    fn cached_closure_tracks_compiled_body_replacement_and_withdrawal() {
        let mut heap = Heap::new();
        let base = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        heap.packages.base_env_id = Some(base);
        let closure = heap.alloc(RObject::Closure {
            formals: ValueId::NIL,
            body: ValueId::NIL,
            env: base,
        });
        let sym = crate::intern::SymbolInterner::new().intern_symbol("f");
        crate::env::define(&mut heap, base, sym, closure).unwrap();
        collect_empty(&mut heap);

        let mut previous = None;
        for n in 1..=2 {
            let constant = heap.alloc(RObject::Integer(vec![n]));
            let code = heap.alloc(RObject::Bytecode(std::rc::Rc::new(
                crate::object::BytecodeChunk {
                    code: vec![],
                    constants: vec![constant],
                },
            )));
            heap.register_compiled_body(closure, code);
            collect_empty(&mut heap);
            collect_empty(&mut heap);
            let snapshot = heap.arena.package_reachability.as_ref().unwrap();
            assert!(snapshot.contains(code) && snapshot.contains(constant));
            if let Some(old) = previous {
                assert!(!heap.is_live(old));
            }
            previous = Some(constant);
        }
        heap.withdraw_compiled_body(closure);
        collect_empty(&mut heap);
        assert!(heap.is_live(closure));
        assert!(!heap.is_live(previous.unwrap()));
    }

    #[test]
    fn cached_package_graph_tracks_changed_frontiers_and_edited_slots() {
        let mut heap = Heap::new();
        let cached_value = heap.alloc(RObject::Integer(vec![1]));
        let cached_list = heap.alloc(RObject::List(vec![cached_value]));
        let old_binding = heap.alloc(RObject::Integer(vec![2]));
        let global = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let base = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let mut interner = crate::intern::SymbolInterner::new();
        let x = interner.intern_symbol("x");
        crate::env::define(&mut heap, base, x, cached_list).unwrap();
        crate::env::define(&mut heap, base, interner.intern_symbol("global"), global).unwrap();
        crate::env::define(&mut heap, global, x, old_binding).unwrap();
        heap.packages.base_env_id = Some(base);
        let (stack, table, extra) = fixture(&heap);
        let roots = RootSet {
            stack: &stack,
            table: &table,
            extra: &extra,
        };
        collect(&mut heap, &roots);

        let new_binding = heap.alloc(RObject::Integer(vec![3]));
        crate::env::define(&mut heap, global, x, new_binding).unwrap();
        assert!(heap.arena.package_reachability.is_some());
        collect(&mut heap, &roots);
        assert!(heap.is_live(new_binding));
        assert!(!heap.is_live(old_binding));

        let replacement = heap.alloc(RObject::Integer(vec![4]));
        let Some(RObject::List(items)) = heap.object_mut(cached_list) else {
            panic!("cached list must be live");
        };
        items[0] = replacement;
        assert!(heap.arena.package_reachability.is_none());
        collect(&mut heap, &roots);
        assert!(heap.is_live(replacement));
        assert!(!heap.is_live(cached_value));

        // The rebuilt snapshot must not retain a new occupant of the
        // removed edge's slot, even on a cache hit without any mutation.
        let fresh = heap.alloc(RObject::Integer(vec![5]));
        assert_eq!(fresh.slot_index(), cached_value.slot_index());
        assert_ne!(fresh.generation(), cached_value.generation());
        assert!(heap.arena.package_reachability.is_some());
        collect(&mut heap, &roots);
        assert!(!heap.is_live(fresh));
        assert!(heap.is_live(replacement));

        heap.packages.base_env_id = None;
        heap.register_loaded_namespace("cached", base);
        collect(&mut heap, &roots);
        assert!(heap.is_live(replacement));

        heap.packages.package_registry.remove("cached");
        collect(&mut heap, &roots);
        assert!(!heap.is_live(replacement));
        assert!(!heap.is_live(new_binding));
    }

    #[test]
    fn marked_slot_does_not_keep_a_stale_weak_key_alive() {
        let mut heap = Heap::new();
        let stale_key = heap.alloc(RObject::S4Object);
        let (stack, table, extra) = fixture(&heap);
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            },
        );
        let live_key = heap.alloc(RObject::S4Object);
        assert_eq!(live_key.slot_index(), stale_key.slot_index());
        let value = heap.alloc(RObject::Integer(vec![42]));
        let weak = heap.alloc(RObject::WeakRef {
            key: stale_key,
            value,
            finalizer: ValueId::NIL,
            on_exit: false,
        });

        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[weak, live_key],
            },
        );
        assert_eq!(outcome.collected, 1);
        assert_eq!(outcome.surviving, 2);
        assert!(heap.is_live(live_key));
        assert!(!heap.is_live(value));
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
    fn marked_weak_value_can_reveal_an_unregistered_weakref() {
        let mut heap = Heap::new();
        let outer_key = heap.alloc(RObject::Real(vec![1.0]));
        let inner_key = heap.alloc(RObject::Real(vec![2.0]));
        let inner_value = heap.alloc(RObject::Real(vec![3.0]));
        let inner = heap.alloc(RObject::WeakRef {
            key: ValueId::NIL,
            value: inner_value,
            finalizer: ValueId::NIL,
            on_exit: false,
        });
        if let Some(RObject::WeakRef { key, .. }) = heap.object_mut(inner) {
            *key = inner_key;
        }
        let outer_value = heap.alloc(RObject::List(vec![inner, inner_key]));
        heap.alloc(RObject::WeakRef {
            key: outer_key,
            value: outer_value,
            finalizer: ValueId::NIL,
            on_exit: false,
        });
        let (stack, table, _) = fixture(&heap);
        let outcome = collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[outer_key],
            },
        );
        assert!(outcome.pending_finalizers.is_empty());
        assert!(heap.is_live(inner_value));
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
        heap.arena
            .pending_finalizers
            .extend(outcome.pending_finalizers);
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

    #[test]
    fn collect_sweeps_dead_canonical_symbol_entries() {
        let mut heap = Heap::new();
        let mut interner = crate::intern::SymbolInterner::new();
        let name = interner.intern_symbol("ephemeral");
        let dead = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        let live_name = interner.intern_symbol("retained");
        let live = heap.install_symbol_object(live_name, ValueId::NIL, ValueId::NIL);
        assert_eq!(heap.arena.canonical_symbols.len(), 2);

        let stack = crate::roots::RootStack::new();
        let table = crate::roots::RootTable::new();
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[live],
            },
        );
        assert!(!heap.is_live(dead));
        assert!(heap.is_live(live));
        assert_eq!(heap.arena.canonical_symbols.len(), 1);
        assert_eq!(
            heap.arena
                .canonical_symbols
                .get(&(live_name, ValueId::NIL, ValueId::NIL)),
            Some(&live)
        );
    }

    #[test]
    fn weak_reference_chain_wakes_linearly_to_fixpoint() {
        let mut heap = Heap::new();
        let keys: Vec<ValueId> = (0..500)
            .map(|i| heap.alloc(RObject::Integer(vec![i])))
            .collect();
        let mut weakrefs = Vec::new();
        for pair in keys.windows(2) {
            let wr = heap.alloc(RObject::WeakRef {
                key: pair[0],
                value: pair[1],
                finalizer: ValueId::NIL,
                on_exit: false,
            });
            weakrefs.push(wr);
        }
        // Reverse registration/discovery order forces worst-case cascading
        // wakeups: only keys[0] and the weakref vector are strongly rooted.
        weakrefs.reverse();
        let holder = heap.alloc(RObject::List(weakrefs));
        let stack = crate::roots::RootStack::new();
        let table = crate::roots::RootTable::new();
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[holder, keys[0]],
            },
        );
        for &key in &keys {
            assert!(heap.is_live(key), "key {key:?} must stay live via chain");
        }
    }
}
