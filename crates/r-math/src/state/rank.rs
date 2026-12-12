//! Exact rank counts. The two most recently requested distributions have
//! inline metadata and a single contiguous allocation each. There is no
//! global cache or pointer back to an interpreter.

use crate::state::MathState;

// A successful virtual reservation need not have physical backing. Bound
// both tables together even for standalone mathlib and uncapped sessions.
// Work is an independent limit: a modest row can be reused billions of
// times. Prefix widths grow geometrically, so the total over a cumulative
// scan is bounded by a geometric series of these per-build costs.
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_TABLE_UPDATES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankError {
    TooLarge,
    MemoryLimit,
    WorkLimit,
}

#[derive(Debug, Default)]
pub(crate) struct RankTable {
    key: (usize, usize),
    width: usize,
    values: Vec<f64>,
}

impl RankTable {
    fn bytes(&self) -> usize {
        self.values.capacity() * size_of::<f64>()
    }

    // Reuse a prefix across d/p/q requests. Grow geometrically to avoid
    // rebuilding on each step of a cumulative sum, never beyond the mode.
    fn count(
        &mut self,
        key: (usize, usize),
        k: usize,
        middle: usize,
        budget: usize,
    ) -> Result<f64, RankError> {
        if self.key == key && k < self.width {
            return Ok(self.values[self.values.len() - self.width + k]);
        }
        let width = (k + 1).next_power_of_two().min(middle + 1);
        // A signed rank table uses just one row. For the rank sum, no
        // subset with statistic <= k needs more than k positive parts.
        let rows = key.0.min(width - 1) + 1;
        let len = rows.checked_mul(width).ok_or(RankError::TooLarge)?;
        let bytes = len
            .checked_mul(size_of::<f64>())
            .filter(|&b| b <= isize::MAX as usize)
            .ok_or(RankError::TooLarge)?;
        if bytes > budget {
            return Err(RankError::MemoryLimit);
        }
        let stages = key.1.min(width - 1);
        // Each stage visits at most the full table. Use division so the
        // operation estimate itself cannot wrap on wasm32.
        if len > MAX_TABLE_UPDATES / stages {
            return Err(RankError::WorkLimit);
        }
        // Admit before invalidating the last key, release its owner before
        // allocating, and only publish a fully initialized replacement.
        *self = Self::default();
        let mut values = Vec::new();
        values
            .try_reserve_exact(len)
            .map_err(|_| RankError::TooLarge)?;
        if values.capacity() > budget / size_of::<f64>() {
            return Err(RankError::MemoryLimit);
        }
        values.resize(len, 0.0);
        values[0] = 1.0;
        if key.0 == 0 {
            for rank in 1..=stages {
                for x in (rank..width).rev() {
                    values[x] += values[x - rank];
                }
            }
        } else {
            fill_wilcox(&mut values, width, rows - 1, stages);
        }
        *self = Self { key, width, values };
        Ok(self.values[len - width + k])
    }
}

// GNU recurrence C(i,j,k) = C(i-1,j,k-j) + C(i,j-1,k), i <= j.
// Row i-1 already describes column j. Descending k leaves all reads of
// column j-1 intact, including those reflected into its lower half. On
// the diagonal C(i,j-1) is C(i-1,j) by exchangeability.
fn fill_wilcox(values: &mut [f64], width: usize, m: usize, n: usize) {
    for j in 1..=n {
        for i in 1..=m.min(j) {
            let row = i * width;
            let prev = row - width;
            let left = if i == j { prev } else { row };
            let support = i * (j - 1);
            for k in (0..=(width - 1).min(i * j / 2)).rev() {
                let a = if k < j { 0.0 } else { values[prev + k - j] };
                let b = values[left + k.min(support - k)];
                values[row + k] = a + b;
            }
        }
    }
}

impl MathState {
    pub fn rank_cache_bytes(&self) -> usize {
        self.signrank_cache.bytes() + self.wilcox_cache.bytes()
    }

    /// The host supplies the total bytes available to both rank tables.
    /// Recompute this allowance for each call, including after a cap change.
    pub fn with_rank_limit(
        &mut self,
        bytes: usize,
        calculate: impl FnOnce(&mut Self) -> f64,
    ) -> Result<f64, RankError> {
        let bytes = self.rank_limit.map_or(bytes, |limit| limit.min(bytes));
        if self.rank_cache_bytes() > bytes {
            self.signrank_cache = RankTable::default();
            self.wilcox_cache = RankTable::default();
        }
        let old = self.rank_limit.replace(bytes);
        self.rank_error = None;
        let result = calculate(self);
        self.rank_limit = old;
        self.rank_error.take().map_or(Ok(result), Err)
    }

    pub(crate) fn rank_failure(&mut self, error: RankError) -> f64 {
        self.rank_error = Some(error);
        f64::NAN
    }

    pub(crate) fn rank_count(&mut self, m: i32, n: i32, k: i32) -> f64 {
        let total = if m == 0 {
            i64::from(n) * (i64::from(n) + 1) / 2
        } else {
            i64::from(m) * i64::from(n)
        };
        if k < 0 || i64::from(k) > total {
            return 0.0;
        }
        if total > i64::from(i32::MAX) {
            return self.rank_failure(RankError::TooLarge);
        }
        let k = k.min(total as i32 - k) as usize;
        if k <= 1 || m == 1 || n == 1 {
            return 1.0;
        }
        let key = (m.min(n) as usize, m.max(n) as usize);
        let (cache, other) = if m == 0 {
            (&mut self.signrank_cache, self.wilcox_cache.bytes())
        } else {
            (&mut self.wilcox_cache, self.signrank_cache.bytes())
        };
        let available = self
            .rank_limit
            .unwrap_or(MAX_CACHE_BYTES)
            .min(MAX_CACHE_BYTES)
            .saturating_sub(other);
        cache
            .count(key, k, total as usize / 2, available)
            .unwrap_or_else(|error| self.rank_failure(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dist::{signrank::*, wilcox::*};

    #[test]
    fn uncapped_rank_requests_bound_both_workspace_and_work() {
        let mut state = MathState::default();
        // Valid i32 support, but several GiB of backing memory.
        assert!(dsignrank_inner(&mut state, 600_000_000., 50_000., false).is_nan());
        assert!(dwilcox_inner(&mut state, 500_000_000., 2., 500_000_000., false).is_nan());
        assert_eq!(state.rank_cache_bytes(), 0);
        // The counts would fit into memory but take billions of updates.
        assert_eq!(
            state.with_rank_limit(usize::MAX, |s| dsignrank_inner(
                s, 1_000_000., 2_000., false
            )),
            Err(RankError::WorkLimit)
        );
        assert_eq!(
            state.with_rank_limit(usize::MAX, |s| dwilcox_inner(
                s,
                100_000.,
                3.,
                100_000_000.,
                false
            )),
            Err(RankError::WorkLimit)
        );
        assert_eq!(state.rank_cache_bytes(), 0);
        // A cheap tail remains valid for the very same large shape.
        assert!(dwilcox_inner(&mut state, 3., 3., 100_000_000., false) > 0.);
        assert_eq!(qsignrank_inner(&mut state, 0.5, 3., true, false), 3.);
    }

    #[test]
    fn ranks_match_enumerated_subsets_in_both_orders() {
        let mut state = MathState::default();
        for n in 1..=10usize {
            let mut sums = vec![0usize; n * (n + 1) / 2 + 1];
            let mut ranks = vec![vec![0usize; n * n + 1]; n + 1];
            for subset in 0..1usize << n {
                let count = subset.count_ones() as usize;
                let total: usize = (1..=n).filter(|i| subset & (1 << (i - 1)) != 0).sum();
                sums[total] += 1;
                ranks[count][total - count * (count + 1) / 2] += 1;
            }
            for (k, &expected) in sums.iter().enumerate() {
                assert_eq!(state.rank_count(0, n as i32, k as i32), expected as f64);
            }
            for (i, counts) in ranks.iter().enumerate().take(n).skip(1) {
                let j = n - i;
                for (k, &expected) in counts.iter().enumerate().take(i * j + 1) {
                    for (m, n) in [(i, j), (j, i)] {
                        assert_eq!(
                            state.rank_count(m as i32, n as i32, k as i32),
                            expected as f64
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rank_limits_cover_both_owners_and_allow_recovery() {
        let mut state = MathState::default();
        let density = |s: &mut MathState| dsignrank_inner(s, 3.0, 8.0, false);
        let first = state.with_rank_limit(32, density).unwrap();
        assert_eq!(state.rank_cache_bytes(), 32);
        assert_eq!(state.with_rank_limit(32, density), Ok(first));
        assert_eq!(
            state.with_rank_limit(32, |s| qwilcox_inner(s, 0.5, 5.0, 6.0, true, false)),
            Err(RankError::MemoryLimit)
        );
        assert_eq!(
            state.with_rank_limit(32, |s| qsignrank_inner(s, 0.5, 12.0, true, false)),
            Err(RankError::MemoryLimit)
        );
        assert_eq!(state.rank_cache_bytes(), 32);
        assert_eq!(state.with_rank_limit(32, density), Ok(first));
        let mut other = MathState::default();
        assert_eq!(
            other.with_rank_limit(0, density),
            Err(RankError::MemoryLimit)
        );
        assert_eq!(other.rank_cache_bytes(), 0);
        assert_eq!(other.with_rank_limit(32, density), Ok(first));
        drop(other);
        assert_eq!(
            state.with_rank_limit(8192, |s| qwilcox_inner(s, 0.5, 5.0, 6.0, true, false)),
            Ok(15.0)
        );
        assert!(state.rank_cache_bytes() > 32);
        assert_eq!(state.with_rank_limit(32, density), Ok(first));
        assert_eq!(state.rank_cache_bytes(), 32);
    }

    #[test]
    fn large_dimensions_and_endpoints_do_not_wrap_or_allocate() {
        let mut state = MathState::default();
        assert_eq!(
            state.with_rank_limit(0, |s| qsignrank_inner(s, 1., 100000., true, false)),
            Ok(5000050000.)
        );
        assert_eq!(
            state.with_rank_limit(0, |s| qwilcox_inner(s, 1., 100000., 100000., true, false)),
            Ok(1e10)
        );
        assert_eq!(
            state.with_rank_limit(0, |s| dwilcox_inner(s, 5., 100000., 100000., false)),
            Err(RankError::TooLarge)
        );
        assert_eq!(
            state.with_rank_limit(0, |s| dsignrank_inner(s, 3., 100000., false)),
            Err(RankError::TooLarge)
        );
        assert_eq!(
            state.with_rank_limit(0, |s| dsignrank_inner(s, 3., 50000., false)),
            Err(RankError::MemoryLimit)
        );
        assert_eq!(
            state.with_rank_limit(0, |s| pwilcox_inner(s, 3., 10000., 10000., true, false)),
            Err(RankError::MemoryLimit)
        );
        assert_eq!(state.rank_cache_bytes(), 0);
        assert!(qsignrank_with_count(0.5, 4., true, false, |_, _| f64::NAN).is_nan());
    }
}
