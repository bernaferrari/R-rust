//! Collection pressure, adaptive thresholds, payload accounting, and heap instrumentation.

use super::Heap;

impl Heap {
    /// High-water mark of simultaneously live slots since the last reset.
    pub fn peak_live_count(&self) -> usize {
        self.peak_live_count
    }

    /// Restart the occupancy high-water measurement at the current live
    /// count — probe harnesses prime the session, reset, then measure one
    /// evaluation without bootstrap occupancy drowning the signal.
    pub fn reset_peak_live_count(&mut self) {
        self.peak_live_count = self.live_count;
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
            .memory_cap_bytes
            .is_some_and(|cap| bytes > cap.saturating_sub(self.payload_bytes))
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
        self.payload_bytes += bytes;
        self.peak_payload_bytes = self.peak_payload_bytes.max(self.payload_bytes);
        if let Some(cap) = self.memory_cap_bytes
            && self.payload_bytes > cap
        {
            self.memory_cap_tripped = true;
        }
    }

    /// Sweep-side accounting — a freed object's payload leaves the
    /// occupancy measure exactly as its allocation entered it.
    pub fn dec_payload(&mut self, bytes: usize) {
        self.payload_bytes = self.payload_bytes.saturating_sub(bytes);
    }

    pub fn payload_bytes(&self) -> usize {
        self.payload_bytes
    }

    /// High-water mark of live payload bytes since the last reset.
    pub fn peak_payload_bytes(&self) -> usize {
        self.peak_payload_bytes
    }

    /// Restart the payload high-water measurement at the current live
    /// payload — the byte analogue of [`Heap::reset_peak_live_count`].
    pub fn reset_peak_payload_bytes(&mut self) {
        self.peak_payload_bytes = self.payload_bytes;
    }

    /// Whether allocation pressure suggests a collection. The collector
    /// itself decides; this is the cheap admission probe. Two independent
    /// measures trip it: object churn (the count backstop, which catches
    /// small-object allocation storms the payload measure underweights)
    /// and live payload bytes (the memory measure, which catches exactly
    /// the wide-vector loop garbage mid-evaluation collection exists for).
    pub fn gc_pressure(&self) -> bool {
        self.allocations_since_gc >= self.next_gc_threshold
            || self.payload_bytes >= self.next_gc_byte_threshold
    }

    pub fn note_collection(&mut self, surviving: usize) {
        self.allocations_since_gc = 0;
        self.collection_count += 1;
        // Grow the threshold geometrically relative to the surviving set so
        // collection frequency stays proportional to live data. The byte
        // threshold keys off the surviving payload measured after the sweep
        // — collection is due when occupancy doubles again, the classic
        // heap-size-proportional trigger, with the floor keeping tiny heaps
        // from collecting every few allocations.
        self.next_gc_threshold = (surviving.max(256) * 2).max(1024);
        self.next_gc_byte_threshold = self.payload_bytes.saturating_mul(2).max(256 * 1024);
    }

    pub fn collection_count(&self) -> usize {
        self.collection_count
    }

    pub fn note_mid_eval_collection(&mut self) {
        self.mid_eval_collection_count += 1;
    }

    pub fn mid_eval_collection_count(&self) -> usize {
        self.mid_eval_collection_count
    }

    pub fn allocations_since_gc(&self) -> usize {
        self.allocations_since_gc
    }
}
