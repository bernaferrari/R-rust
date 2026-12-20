//! Collection pressure, adaptive thresholds, payload accounting, and heap instrumentation.

use super::{Heap, state::Uncaught};
use crate::eval::EvalError;

pub type DiagnosticCharge = WorkspaceCharge;

/// A buffer can outlive the call or the heap which admitted it. Retain
/// only its arena's counter, so even after swaps Drop debits that owner.
#[derive(Debug)]
#[must_use]
pub struct WorkspaceCharge {
    owner: std::rc::Rc<std::cell::Cell<usize>>,
    bytes: usize,
}

impl WorkspaceCharge {
    pub(crate) fn resize(&mut self, heap: &mut Heap, bytes: usize) -> Result<(), EvalError> {
        assert!(std::rc::Rc::ptr_eq(
            &self.owner,
            &heap.arena.workspace_bytes
        ));
        if bytes > self.bytes {
            heap.check_allocation(bytes - self.bytes, 1)?;
        }
        debug_assert!(self.owner.get() >= self.bytes);
        let next = self
            .owner
            .get()
            .saturating_sub(self.bytes)
            .checked_add(bytes)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        self.owner.set(next);
        self.bytes = bytes;
        heap.arena.peak_payload_bytes = heap.arena.peak_payload_bytes.max(heap.payload_bytes());
        Ok(())
    }

    /// One aggregate per originating arena suffices for the interner.
    pub(crate) fn retain_in(mut self, charges: &mut Vec<Self>) {
        if let Some(current) = charges
            .iter_mut()
            .find(|entry| std::rc::Rc::ptr_eq(&entry.owner, &self.owner))
        {
            current.bytes += std::mem::take(&mut self.bytes);
        } else {
            charges.push(self);
        }
    }
}

impl Drop for WorkspaceCharge {
    fn drop(&mut self) {
        debug_assert!(self.owner.get() >= self.bytes);
        self.owner.set(self.owner.get().saturating_sub(self.bytes));
    }
}

impl Heap {
    pub fn reserve_diagnostic(&mut self, bytes: usize) -> Result<DiagnosticCharge, EvalError> {
        self.reserve_workspace(bytes)
    }

    pub fn reserve_workspace(&mut self, bytes: usize) -> Result<WorkspaceCharge, EvalError> {
        let mut charge = WorkspaceCharge {
            owner: self.arena.workspace_bytes.clone(),
            bytes: 0,
        };
        charge.resize(self, bytes)?;
        Ok(charge)
    }

    /// No charge is needed between frames while the signal simply moves.
    /// Reentry can allocate or change the cap. Charge the suspended text
    /// until control comes back, including when a handler supersedes it.
    pub fn hold_pending_error(
        &mut self,
        outcome: &mut crate::eval::EvalResult,
    ) -> Option<DiagnosticCharge> {
        let Err(crate::eval::RSignal::Error(error)) = outcome else {
            return None;
        };
        let bytes = error.dynamic_capacity();
        if bytes == 0 {
            return None;
        }
        match self.reserve_diagnostic(bytes) {
            Ok(charge) => Some(charge),
            Err(denied) => {
                // Cleanup must still run on budget denial. Drop the owned
                // text and carry the static diagnostic through cleanup.
                *outcome = Err(denied.into());
                None
            }
        }
    }
}

impl Heap {
    /// GNU's errbuf preserves invalid bytes in the middle of messages.
    pub fn error_message_bytes(&self) -> &[u8] {
        &self.arena.err_message
    }

    /// A valid UTF-8 diagnostic normally lives in the errbuf itself. Caught
    /// errors may replace the errbuf later, without changing this snapshot.
    pub fn uncaught_error_text(&self) -> Option<&str> {
        match &self.arena.uncaught {
            Uncaught::Empty => None,
            Uncaught::Shared => std::str::from_utf8(&self.arena.err_message).ok(),
            Uncaught::Owned(bytes) => std::str::from_utf8(bytes).ok(),
            Uncaught::Denied => Some("Error: memory limit exceeded\n"),
        }
    }

    /// Use the static fallback when even the temporary projection cannot
    /// be admitted. Leave the last successfully stored errbuf intact.
    pub fn deny_uncaught_error(&mut self) {
        let old = std::mem::replace(&mut self.arena.uncaught, Uncaught::Denied);
        if let Uncaught::Owned(bytes) = old {
            let capacity = bytes.capacity();
            drop(bytes);
            self.dec_payload(capacity);
        }
    }

    /// Cache the host projection without retaining any host-owned buffer.
    /// A parse diagnostic has no replacement errbuf. Escaped bytes or text
    /// beyond the errbuf limit require a separate, independently charged copy.
    pub fn retain_uncaught_error(
        &mut self,
        raw: Option<&[u8]>,
        text: &str,
    ) -> Result<(), EvalError> {
        self.deny_uncaught_error();
        if let Some(raw) = raw {
            self.retain_error_message(raw)?;
        }
        self.arena.uncaught = if text.as_bytes() == self.error_message_bytes() {
            Uncaught::Shared
        } else {
            Uncaught::Owned(self.copy_diagnostic(text.as_bytes())?)
        };
        Ok(())
    }

    fn copy_diagnostic(&mut self, bytes: &[u8]) -> Result<Vec<u8>, EvalError> {
        self.check_allocation(bytes.len(), 1)?;
        let mut next = Vec::new();
        next.try_reserve_exact(bytes.len())
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        self.check_allocation(next.capacity(), 1)?;
        self.admit_payload(next.capacity());
        next.extend_from_slice(bytes);
        Ok(next)
    }

    /// Non-slot diagnostics belong to this arena through collection and
    /// unwind. A later caught error must not overwrite shared storage.
    pub fn retain_error_message(&mut self, bytes: &[u8]) -> Result<(), EvalError> {
        let bytes = self.io.native_encoding.printf_prefix(bytes, 8192);
        if bytes == self.error_message_bytes() {
            return Ok(());
        }
        if matches!(self.arena.uncaught, Uncaught::Shared) {
            // Allocate before detaching. On denial both readers retain the
            // previous value; on success move its existing charge with it.
            let next = self.copy_diagnostic(bytes)?;
            let previous = std::mem::replace(&mut self.arena.err_message, next);
            self.arena.uncaught = Uncaught::Owned(previous);
            return Ok(());
        }
        if bytes.len() == self.arena.err_message.len() {
            self.arena.err_message.copy_from_slice(bytes);
            return Ok(());
        }
        // Check net delta and allocate the replacement before dropping the
        // old buffer so a denied or failed resize keeps the prior message intact.
        let old = self.arena.err_message.capacity();
        let mut next = Vec::new();
        if !bytes.is_empty() {
            self.check_allocation(bytes.len().saturating_sub(old), 1)?;
            next.try_reserve_exact(bytes.len())
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            self.check_allocation(next.capacity().saturating_sub(old), 1)?;
            next.extend_from_slice(bytes);
        }
        let new_cap = next.capacity();
        self.arena.err_message = next;
        if new_cap >= old {
            self.admit_payload(new_cap - old);
        } else {
            self.dec_payload(old - new_cap);
        }
        Ok(())
    }

    /// Cooperative cancellation for long-running numerical routines.
    pub fn check_numerical_limits(&self) -> Result<(), crate::eval::EvalError> {
        if self
            .limits
            .cancellation
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(crate::eval::EvalError::TypeError("operation cancelled"));
        }
        if self
            .limits
            .eval_deadline
            .is_some_and(|t| web_time::Instant::now() >= t)
        {
            return Err(crate::eval::EvalError::TypeError(
                "evaluation time limit exceeded",
            ));
        }
        Ok(())
    }

    /// High-water mark of simultaneously live slots since the last reset.
    pub fn peak_live_count(&self) -> usize {
        self.arena.peak_live_count
    }

    /// Restart the occupancy high-water measurement at the current live
    /// count — probe harnesses prime the session, reset, then measure one
    /// evaluation without bootstrap occupancy drowning the signal.
    pub fn reset_peak_live_count(&mut self) {
        self.arena.peak_live_count = self.arena.live_count;
    }

    /// Check the requested payload before constructing its backing Vec.
    pub fn check_allocation(
        &self,
        count: usize,
        element_bytes: usize,
    ) -> Result<(), crate::eval::EvalError> {
        let bytes = count
            .checked_mul(element_bytes)
            .filter(|&n| n <= isize::MAX as usize)
            .ok_or(crate::eval::EvalError::TypeError("allocation is too large"))?;
        if self
            .limits
            .memory_cap_bytes
            .is_some_and(|cap| bytes > cap.saturating_sub(self.payload_bytes()))
        {
            return Err(crate::eval::EvalError::TypeError("memory limit exceeded"));
        }
        Ok(())
    }

    /// Admission-side payload accounting shared by slot allocation and
    /// in-place ALTREP expansion. The peak measures honest live occupancy at
    /// its highest point; a host byte-cap crossing is sticky even when later
    /// collection reclaims the object.
    pub(crate) fn admit_payload(&mut self, bytes: usize) {
        self.arena.payload_bytes += bytes;
        self.arena.peak_payload_bytes = self.arena.peak_payload_bytes.max(self.payload_bytes());
        if let Some(cap) = self.limits.memory_cap_bytes
            && self.payload_bytes() > cap
        {
            self.limits.memory_cap_tripped = true;
        }
    }

    /// Sweep-side accounting — a freed object's payload leaves the
    /// occupancy measure exactly as its allocation entered it.
    pub fn dec_payload(&mut self, bytes: usize) {
        self.arena.payload_bytes = self.arena.payload_bytes.saturating_sub(bytes);
    }

    pub fn payload_bytes(&self) -> usize {
        // A math state owns its buffers even across GC. Derive this term
        // from the owner so replacing or dropping it cannot strand a charge.
        let (logical, padding) = self.adjusted_storage();
        let overhead = if self.arena.account_storage {
            self.storage_overhead(padding)
        } else {
            0
        };
        logical
            .saturating_add(overhead)
            .saturating_add(self.graphics.scene_bytes())
            .saturating_add(self.arena.workspace_bytes.get())
            .saturating_add(self.math.rank_cache_bytes())
    }

    /// Evaluate one exact-rank request with room reserved for its output.
    pub fn rank_distribution(
        &mut self,
        output_len: usize,
        calculate: impl FnOnce(&mut r_math::MathState) -> f64,
    ) -> Result<f64, crate::eval::EvalError> {
        use r_math::state::RankError;
        self.check_numerical_limits()?;
        let output = output_len
            .checked_mul(size_of::<f64>())
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        let available = self
            .limits
            .memory_cap_bytes
            .unwrap_or(usize::MAX)
            .saturating_sub(
                self.payload_bytes()
                    .saturating_sub(self.math.rank_cache_bytes()),
            )
            .checked_sub(output)
            .ok_or(EvalError::TypeError("memory limit exceeded"))?;
        let result = self.math.with_rank_limit(available, calculate);
        self.arena.peak_payload_bytes = self.arena.peak_payload_bytes.max(self.payload_bytes());
        result.map_err(|err| match err {
            RankError::WorkLimit => EvalError::TypeError("exact rank computation is too large"),
            RankError::TooLarge => EvalError::TypeError("allocation is too large"),
            RankError::MemoryLimit => EvalError::TypeError("memory limit exceeded"),
        })
    }

    /// High-water mark of live payload bytes since the last reset.
    pub fn peak_payload_bytes(&self) -> usize {
        self.arena.peak_payload_bytes
    }

    /// Restart the payload high-water measurement at the current live
    /// payload — the byte analogue of [`Heap::reset_peak_live_count`].
    pub fn reset_peak_payload_bytes(&mut self) {
        self.arena.peak_payload_bytes = self.payload_bytes();
    }

    /// Whether allocation pressure suggests a collection. The collector
    /// itself decides; this is the cheap admission probe. Two independent
    /// measures trip it: object churn (the count backstop, which catches
    /// small-object allocation storms the payload measure underweights)
    /// and live payload bytes (the memory measure, which catches exactly
    /// the wide-vector loop garbage mid-evaluation collection exists for).
    pub fn gc_pressure(&self) -> bool {
        self.arena.allocations_since_gc >= self.gc_allocation_threshold()
            || self.payload_bytes() >= self.gc_byte_threshold()
    }

    /// Live payload byte count that triggers collection.
    ///
    /// With a bounded memory cap the geometric doubling threshold can exceed
    /// remaining headroom (especially once physical slot pages are accounted
    /// in `payload_bytes`). Collect halfway through the available headroom
    /// above the surviving bytes from the last sweep — the byte analogue of
    /// [`Heap::gc_allocation_threshold`].
    pub fn gc_byte_threshold(&self) -> usize {
        self.limits
            .memory_cap_bytes
            .map_or(self.arena.next_gc_byte_threshold, |cap| {
                let survivors = self.arena.surviving_payload_bytes.min(cap);
                let headroom = cap.saturating_sub(survivors);
                let margin = (headroom / 2).max(256 * 1024).min(headroom);
                let bounded = survivors.saturating_add(margin);
                self.arena.next_gc_byte_threshold.min(bounded)
            })
    }

    /// Allocation count since the previous sweep that triggers collection.
    pub fn gc_allocation_threshold(&self) -> usize {
        // With a bounded arena the geometric threshold can exceed all
        // remaining space. Collect halfway through the available slots.
        self.limits
            .node_cap
            .map_or(self.arena.next_gc_threshold, |cap| {
                let survivors = self
                    .live_count()
                    .saturating_sub(self.arena.allocations_since_gc);
                self.arena
                    .next_gc_threshold
                    .min((cap.saturating_sub(survivors) / 2).max(1024))
            })
    }

    /// A new statement can enter a primitive which must defer GC until
    /// all its Rust-local operands are safe. When most slots survived the
    /// last sweep, reserve extra headroom for such a burst. At or below
    /// half capacity the ordinary half-free-space threshold still applies.
    pub(crate) fn statement_node_pressure(&self) -> bool {
        let Some(cap) = self.limits.node_cap else {
            return false;
        };
        let allocated = self.arena.allocations_since_gc;
        let survivors = self.live_count().saturating_sub(allocated);
        let free = cap.saturating_sub(survivors);
        if survivors <= free {
            return false;
        }
        // Scale the allocation interval by the ratio of total to free
        // slots. Retain the same floor as the ordinary pressure check.
        let scale = cap / free.max(1);
        allocated >= (free / 2 / scale.max(1)).max(1024)
    }

    pub fn note_collection(&mut self, surviving: usize) {
        self.arena.allocations_since_gc = 0;
        self.arena.collection_count += 1;
        // Grow the threshold geometrically relative to the surviving set so
        // collection frequency stays proportional to live data. The byte
        // threshold keys off the surviving payload measured after the sweep
        // — collection is due when occupancy doubles again, the classic
        // heap-size-proportional trigger, with the floor keeping tiny heaps
        // from collecting every few allocations.
        self.arena.next_gc_threshold = (surviving.max(256) * 2).max(1024);
        let surviving_bytes = self.payload_bytes();
        self.arena.surviving_payload_bytes = surviving_bytes;
        self.arena.next_gc_byte_threshold = surviving_bytes.saturating_mul(2).max(256 * 1024);
    }

    pub fn collection_count(&self) -> usize {
        self.arena.collection_count
    }

    pub fn note_mid_eval_collection(&mut self) {
        self.arena.mid_eval_collection_count += 1;
    }

    pub fn mid_eval_collection_count(&self) -> usize {
        self.arena.mid_eval_collection_count
    }

    pub fn allocations_since_gc(&self) -> usize {
        self.arena.allocations_since_gc
    }
}

#[cfg(test)]
mod retained_error_tests {
    use super::*;
    use crate::gc::{RootSet, collect};
    use crate::roots::{RootStack, RootTable};

    #[test]
    fn retained_error_survives_gc_and_budget_denial_on_its_own_heap() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 128);
        heap.retain_error_message(&[b'x'; 128]).unwrap();
        assert_eq!(heap.payload_bytes(), base + 128);
        heap.retain_error_message(&[b'y'; 128]).unwrap();
        assert!(matches!(
            heap.retain_error_message(&[b'z'; 129]),
            Err(crate::eval::EvalError::TypeError("memory limit exceeded"))
        ));
        let mut other = Heap::new();
        other.retain_error_message(b"other session").unwrap();
        drop(other);
        collect(
            &mut heap,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        assert_eq!(heap.error_message_bytes(), &[b'y'; 128]);
        assert_eq!(heap.payload_bytes(), base + 128);
        heap.retain_error_message(b"a\xff").unwrap();
        assert_eq!(heap.error_message_bytes(), b"a\xff");
        assert_eq!(heap.payload_bytes(), base + 2);
        heap.retain_error_message(b"").unwrap();
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn retained_error_trims_a_split_scalar_at_the_errbuf_boundary() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let prefix = "a".repeat(8190);
        heap.retain_error_message(format!("{prefix}本").as_bytes())
            .unwrap();
        assert_eq!(heap.error_message_bytes(), prefix.as_bytes());
        assert_eq!(heap.payload_bytes(), base + prefix.len());
    }

    #[test]
    fn uncaught_storage_moves_with_its_arena_and_detaches_once() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 8);
        heap.retain_uncaught_error(Some(b"original"), "original")
            .unwrap();
        assert_eq!(heap.payload_bytes(), base + 8);
        assert_eq!(
            heap.uncaught_error_text().unwrap().as_ptr(),
            heap.error_message_bytes().as_ptr()
        );
        // A same-size replacement also needs storage when two readers
        // would otherwise observe each other's writes.
        assert!(heap.retain_error_message(b"new text").is_err());
        assert_eq!(heap.uncaught_error_text(), Some("original"));
        assert_eq!(heap.error_message_bytes(), b"original");
        heap.limits.memory_cap_bytes = Some(base + 16);
        heap.retain_error_message(b"new text").unwrap();
        assert_eq!(heap.payload_bytes(), base + 16);
        heap.retain_error_message(b"later").unwrap();
        assert_eq!(heap.payload_bytes(), base + 13);
        let mut owner = std::mem::take(&mut heap);
        drop(heap);
        collect(
            &mut owner,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        assert_eq!(owner.payload_bytes(), base + 13);
        assert_eq!(owner.error_message_bytes(), b"later");
        assert_eq!(owner.uncaught_error_text(), Some("original"));
        // No newly allocated message can be retained after revocation.
        owner.limits.memory_cap_bytes = Some(base);
        assert!(owner.retain_uncaught_error(None, "cannot fit").is_err());
        assert_eq!(owner.payload_bytes(), base + 5);
        assert_eq!(
            owner.uncaught_error_text(),
            Some("Error: memory limit exceeded\n")
        );
        owner.retain_error_message(b"").unwrap();
        assert_eq!(owner.payload_bytes(), base);
        owner.limits.memory_cap_bytes = Some(base + 2);
        owner.retain_uncaught_error(Some(b"ok"), "ok").unwrap();
        assert_eq!(owner.payload_bytes(), base + 2);
        assert_eq!(owner.uncaught_error_text(), Some("ok"));
    }

    #[test]
    fn escaped_error_bytes_and_projection_are_admitted_independently() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 6);
        assert!(
            heap.retain_uncaught_error(Some(b"x\xff"), r"x\xff")
                .is_err()
        );
        assert_eq!(heap.error_message_bytes(), b"x\xff");
        assert_eq!(heap.payload_bytes(), base + 2);
        heap.limits.memory_cap_bytes = Some(base + 7);
        heap.retain_uncaught_error(Some(b"x\xff"), r"x\xff")
            .unwrap();
        assert_eq!(heap.payload_bytes(), base + 7);
        assert_eq!(heap.uncaught_error_text(), Some(r"x\xff"));
        heap.retain_uncaught_error(Some(b"next"), "next").unwrap();
        assert_eq!(heap.payload_bytes(), base + 4);
    }

    #[test]
    fn suspended_diagnostic_follows_the_owner_through_nested_cleanup() {
        use crate::eval::RSignal;
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let mut text = String::with_capacity(64);
        text.push_str("bad");
        let bytes = text.capacity();
        heap.limits.memory_cap_bytes = Some(base + bytes + 3);
        let mut outcome = Err(RSignal::error(EvalError::Condition(text)));
        let guard = heap.hold_pending_error(&mut outcome).unwrap();
        let second = heap.reserve_diagnostic(3).unwrap();
        assert_eq!(heap.payload_bytes(), base + bytes + 3);
        assert!(heap.check_allocation(1, 1).is_err());
        let mut owner = std::mem::take(&mut heap);
        let new_base = heap.payload_bytes();
        owner.limits.memory_cap_bytes = Some(base);
        collect(
            &mut owner,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        drop(second);
        assert_eq!(owner.payload_bytes(), base + bytes);
        assert_eq!(heap.payload_bytes(), new_base);
        drop(guard);
        assert_eq!(owner.payload_bytes(), base);
        assert!(owner.hold_pending_error(&mut outcome).is_none());
        assert_eq!(
            outcome,
            Err(RSignal::error(EvalError::TypeError(
                "memory limit exceeded"
            )))
        );
        owner.limits.memory_cap_bytes = Some(base + bytes);
        let escaped = owner.reserve_diagnostic(bytes).unwrap();
        drop(owner);
        drop(escaped);
        assert_eq!(heap.payload_bytes(), new_base);
    }

    #[test]
    fn on_exit_observes_only_the_current_unwind_payload() {
        use crate::{
            eval::{RSignal, finish_closure_activation},
            id::ValueId,
            intern::SymbolInterner,
            object::RObject,
            primitive_ids::{ABS, LENGTH},
        };
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let frame = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let handlers = [LENGTH, ABS]
            .into_iter()
            .map(|id| {
                let op = heap.alloc(RObject::Primitive(id));
                heap.alloc(RObject::Language {
                    car: op,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                })
            })
            .collect();
        heap.eval.exit_handlers.insert(frame, handlers);
        heap.eval.primitive_dispatcher = Some(|heap, _, id, _, _| match id {
            LENGTH => {
                assert_eq!(heap.arena.workspace_bytes.get(), 8);
                Err(EvalError::Condition("new".to_string()).into())
            }
            ABS => {
                assert_eq!(heap.arena.workspace_bytes.get(), 3);
                Ok(ValueId::NIL)
            }
            _ => panic!("unexpected primitive"),
        });
        let outcome = Err(RSignal::error(EvalError::Condition("original".to_string())));
        assert_eq!(
            finish_closure_activation(&mut heap, &mut names, frame, outcome),
            Err(RSignal::error(EvalError::Condition("new".to_string())))
        );
        assert_eq!(heap.arena.workspace_bytes.get(), 0);
    }
}

#[cfg(test)]
mod rank_cache_tests {
    use super::*;
    use r_math::dist::signrank::dsignrank_inner;

    #[test]
    fn rank_cache_tracks_its_math_owner_through_gc_and_replacement() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let density = |state: &mut r_math::MathState| dsignrank_inner(state, 3., 8., false);
        heap.limits.memory_cap_bytes = Some(base + 39);
        assert!(matches!(
            heap.rank_distribution(1, density),
            Err(crate::eval::EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), base);
        heap.limits.memory_cap_bytes = Some(base + 40);
        let first = heap.rank_distribution(1, density).unwrap();
        assert_eq!(heap.payload_bytes(), base + 32);
        assert_eq!(heap.peak_payload_bytes(), base + 32);
        assert!(heap.check_allocation(9, 1).is_err());
        crate::gc::collect(
            &mut heap,
            &crate::gc::RootSet {
                stack: &crate::roots::RootStack::new(),
                table: &crate::roots::RootTable::new(),
                extra: &[],
            },
        );
        assert_eq!(heap.payload_bytes(), base + 32);
        assert_eq!(heap.rank_distribution(1, density), Ok(first));
        heap.math = r_math::MathState::default();
        assert_eq!(heap.payload_bytes(), base);
        assert_eq!(heap.rank_distribution(1, density), Ok(first));
    }

    #[test]
    fn gc_byte_threshold_bounds_geometric_doubling_within_memory_cap() {
        let mut heap = Heap::new();
        heap.set_resident_limit(None);
        // Simulate a 32 MiB surviving resident baseline after collection.
        heap.admit_payload(32 * 1024 * 1024);
        heap.note_collection(1);
        let surviving = heap.payload_bytes();
        assert!(heap.gc_byte_threshold() >= surviving * 2);

        // Under a 64 MiB cap, the threshold must stay halfway through the
        // remaining headroom instead of exceeding or matching the cap itself.
        let cap = 64 * 1024 * 1024;
        heap.set_resident_limit(Some(cap));
        let bounded = heap.gc_byte_threshold();
        assert_eq!(bounded, surviving + (cap - surviving) / 2);
        assert!(bounded < cap);

        // Tiny remaining headroom never pushes the threshold above the cap.
        heap.set_resident_limit(Some(surviving + 4096));
        assert_eq!(heap.gc_byte_threshold(), surviving + 4096);
    }

    #[test]
    fn retain_error_message_preserves_prior_message_on_allocation_denial() {
        let mut heap = Heap::new();
        heap.retain_error_message(b"first").unwrap();
        let cap = heap.payload_bytes() + 10;
        heap.set_resident_limit(Some(cap));
        let too_big = vec![b'x'; 1024];
        assert!(heap.retain_error_message(&too_big).is_err());
        assert_eq!(heap.error_message_bytes(), b"first");
        heap.retain_error_message(b"ok").unwrap();
        assert_eq!(heap.error_message_bytes(), b"ok");
    }
}
