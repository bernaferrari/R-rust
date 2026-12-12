//! Collection pressure, adaptive thresholds, payload accounting, and heap instrumentation.

use super::Heap;

impl Heap {
    /// GNU's errbuf preserves invalid bytes in the middle of messages.
    pub fn error_message_bytes(&self) -> &[u8] {
        &self.arena.err_message
    }

    /// Keep the retained bytes and their charge on the same arena. GC sweeps
    /// slot payloads only, so this charge survives a collection in a handler.
    pub fn retain_error_message(&mut self, bytes: &[u8]) -> Result<(), crate::eval::EvalError> {
        let bytes = if bytes.len() > 8191 {
            &bytes[..crate::diagnostic::mbcs_truncate_tail_len(&bytes[..8191])]
        } else {
            bytes
        };
        let old = self.arena.err_message.capacity();
        if bytes.len() == self.arena.err_message.len() {
            self.arena.err_message.copy_from_slice(bytes);
            return Ok(());
        }
        // A denied growth leaves the previous message intact. Free the old
        // storage before allocating so replacement fits even at the limit.
        self.check_allocation(bytes.len().saturating_sub(old), 1)?;
        drop(std::mem::take(&mut self.arena.err_message));
        self.dec_payload(old);
        let mut next = Vec::new();
        next.try_reserve_exact(bytes.len())
            .map_err(|_| crate::eval::EvalError::TypeError("allocation is too large"))?;
        self.check_allocation(next.capacity(), 1)?;
        self.admit_payload(next.capacity());
        next.extend_from_slice(bytes);
        self.arena.err_message = next;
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
        self.arena
            .payload_bytes
            .saturating_add(self.math.rank_cache_bytes())
    }

    /// Evaluate one exact-rank request with room reserved for its output.
    pub fn rank_distribution(
        &mut self,
        output_len: usize,
        calculate: impl FnOnce(&mut r_math::MathState) -> f64,
    ) -> Result<f64, crate::eval::EvalError> {
        use crate::eval::EvalError;
        use r_math::state::RankError;
        self.check_numerical_limits()?;
        let output = output_len
            .checked_mul(size_of::<f64>())
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        let available = self
            .limits
            .memory_cap_bytes
            .unwrap_or(usize::MAX)
            .saturating_sub(self.arena.payload_bytes)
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
            || self.payload_bytes() >= self.arena.next_gc_byte_threshold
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
        self.arena.next_gc_byte_threshold = self.payload_bytes().saturating_mul(2).max(256 * 1024);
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
}
