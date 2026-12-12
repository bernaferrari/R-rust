//! Collection pressure, adaptive thresholds, payload accounting, and heap instrumentation.

use super::Heap;

impl Heap {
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
            .is_some_and(|cap| bytes > cap.saturating_sub(self.arena.payload_bytes))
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
        self.arena.peak_payload_bytes = self.arena.peak_payload_bytes.max(self.arena.payload_bytes);
        if let Some(cap) = self.limits.memory_cap_bytes
            && self.arena.payload_bytes > cap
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
        self.arena.payload_bytes
    }

    /// High-water mark of live payload bytes since the last reset.
    pub fn peak_payload_bytes(&self) -> usize {
        self.arena.peak_payload_bytes
    }

    /// Restart the payload high-water measurement at the current live
    /// payload — the byte analogue of [`Heap::reset_peak_live_count`].
    pub fn reset_peak_payload_bytes(&mut self) {
        self.arena.peak_payload_bytes = self.arena.payload_bytes;
    }

    /// Whether allocation pressure suggests a collection. The collector
    /// itself decides; this is the cheap admission probe. Two independent
    /// measures trip it: object churn (the count backstop, which catches
    /// small-object allocation storms the payload measure underweights)
    /// and live payload bytes (the memory measure, which catches exactly
    /// the wide-vector loop garbage mid-evaluation collection exists for).
    pub fn gc_pressure(&self) -> bool {
        self.arena.allocations_since_gc >= self.gc_allocation_threshold()
            || self.arena.payload_bytes >= self.arena.next_gc_byte_threshold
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
        self.arena.next_gc_byte_threshold =
            self.arena.payload_bytes.saturating_mul(2).max(256 * 1024);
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
