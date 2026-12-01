//! The pure world's session-owned random stream — GNU's Mersenne
//! Twister with the exact seeding scramble, tempering, and inversion
//! normal generation, ported operation-for-operation from the old
//! world's rng_core so streams reproduce GNU byte-exactly. The state
//! lives on the heap: no thread-locals, no raw pointers, no install
//! dance — ownership is plain &mut exactly as the architecture doc's
//! RngState discipline.

use crate::eval::{EvalError, RSignal};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// GNU's fixup: uniforms never land exactly on 0 or 1.
fn fixup(x: f64) -> f64 {
    const I2_32M1: f64 = 2.328306437080797e-10; // 1/(2^32 - 1)
    if x <= 0.0 {
        return 0.5 * I2_32M1;
    }
    if (1.0 - x) <= 0.0 {
        return 1.0 - 0.5 * I2_32M1;
    }
    x
}

const MT_N: usize = 624;
const MT_M: usize = 397;
const MT_MATRIX_A: u32 = 0x9908b0df;
const MT_UPPER_MASK: u32 = 0x80000000;
const MT_LOWER_MASK: u32 = 0x7fffffff;
const MT_TEMPERING_MASK_B: u32 = 0x9d2c5680;
const MT_TEMPERING_MASK_C: u32 = 0xefc60000;
const BIG: f64 = 134217728.0; // 2^27

/// The Mersenne-Twister stream exactly as GNU carries it: 624 working
/// words plus the twist index. `mti == MT_N + 1` is GNU's uninitialized
/// sentinel — the first draw seeds 4357 exactly as mt_genrand does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RngKind {
    MersenneTwister,
    WichmannHill,
}

impl RngKind {
    /// RNG_Table ordinals exactly as Random.h — Wichmann-Hill is 0,
    /// Mersenne-Twister 3.
    pub fn ordinal(self) -> i32 {
        match self {
            RngKind::WichmannHill => 0,
            RngKind::MersenneTwister => 3,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            RngKind::WichmannHill => "Wichmann-Hill",
            RngKind::MersenneTwister => "Mersenne-Twister",
        }
    }
    /// GNU's per-kind state-word counts excluding the kinds header.
    pub fn n_seed(self) -> usize {
        match self {
            RngKind::WichmannHill => 3,
            RngKind::MersenneTwister => MT_N + 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PureRng {
    /// GNU's sample.kind state — false is Rejection (the default since
    /// R 3.6.0), true the legacy Rounding branch of walker sampling.
    /// Lives session-locally exactly as the generator state does.
    pub sample_kind_rounding: bool,
    mt: [u32; MT_N],
    mti: usize,
    wh: [u32; 3],
    pub kind: RngKind,
}

impl Default for PureRng {
    fn default() -> Self {
        PureRng {
            sample_kind_rounding: false,
            mt: [0; MT_N],
            mti: MT_N + 1,
            wh: [1, 1, 1],
            kind: RngKind::MersenneTwister,
        }
    }
}

impl PureRng {
    /// GNU's mt_sgenrand: the 69069 interleave filling the words.
    fn sgenrand(&mut self, seed: u32) {
        let mut s = seed;
        for word in self.mt.iter_mut() {
            *word = s & 0xffff0000;
            s = 69069u32.wrapping_mul(s).wrapping_add(1);
            *word |= (s & 0xffff0000) >> 16;
            s = 69069u32.wrapping_mul(s).wrapping_add(1);
        }
    }

    /// set.seed exactly as RNG_Init for the Mersenne-Twister kind:
    /// fifty scramble iterations, the fill continuing the scramble,
    /// and FixupSeeds' mti reset — the all-zero guard included.
    /// GNU's `.Random.seed` lattice exactly — the twist index and word
    /// array exporting exactly as RNG.c arranges.
    pub fn export_state(&self) -> (usize, [u32; MT_N]) {
        (self.mti, self.mt)
    }

    pub fn import_state(&mut self, mti: usize, words: [u32; MT_N]) {
        self.mt = words;
        self.mti = mti;
    }

    pub fn wh_state(&self) -> [u32; 3] {
        self.wh
    }

    pub fn import_wh(&mut self, words: [u32; 3]) {
        self.wh = words;
    }

    pub fn set_seed(&mut self, seed: i64) {
        let mut s = seed as i32;
        for _ in 0..50 {
            s = s.wrapping_mul(69069).wrapping_add(1);
        }
        match self.kind {
            RngKind::MersenneTwister => {
                // The fill covers mti's slot first exactly as GNU fills
                // i_seed[0..=624] before FixupSeeds resets the index.
                let mut fill = [0u32; MT_N + 1];
                for word in fill.iter_mut() {
                    s = s.wrapping_mul(69069).wrapping_add(1);
                    *word = s as u32;
                }
                self.mt.copy_from_slice(&fill[1..]);
                self.mti = MT_N;
                // FixupSeeds' all-zero guard reinitializes; the scramble
                // never produces it, but mirror the check exactly.
                if self.mt.iter().all(|w| *w == 0) {
                    self.mti = MT_N + 1;
                }
            }
            RngKind::WichmannHill => {
                // RNG.c's per-kind scramble consumption: one LCG word per
                // seed word reduced mod the WH moduli, zeros mapping to 1
                // exactly as FixupSeeds.
                const WH_MOD: [u32; 3] = [30269, 30307, 30323];
                for (wh, &modulus) in self.wh.iter_mut().zip(WH_MOD.iter()) {
                    s = s.wrapping_mul(69069).wrapping_add(1);
                    let w = (s as u32) % modulus;
                    *wh = if w == 0 { 1 } else { w };
                }
            }
        }
    }

    /// One uniform in [0,1) exactly as mt_genrand + fixup: the twist
    /// runs when the index exhausts, tempering is the four-step xor
    /// cascade, and the scale constant is 1/2^32 exactly as GNU's
    /// (note: not the fixup constant — the asymmetry is GNU's own).
    pub fn unif(&mut self) -> f64 {
        if self.kind == RngKind::WichmannHill {
            // Wichmann-Hill exactly as RNG.c: the three multiplicative
            // generators advance mod their primes, the sum's fractional
            // part passes through fixup.
            const WH_MOD: [u32; 3] = [30269, 30307, 30323];
            const WH_MUL: [u32; 3] = [171, 172, 170];
            let mut sum = 0.0f64;
            for i in 0..3 {
                self.wh[i] = ((self.wh[i] as u64 * WH_MUL[i] as u64) % WH_MOD[i] as u64) as u32;
                sum += self.wh[i] as f64 / WH_MOD[i] as f64;
            }
            return fixup(sum - sum.floor());
        }
        if self.mti >= MT_N {
            if self.mti == MT_N + 1 {
                self.sgenrand(4357);
            }
            let mt = &mut self.mt;
            let mut kk = 0usize;
            while kk < MT_N - MT_M {
                let y = (mt[kk] & MT_UPPER_MASK) | (mt[kk + 1] & MT_LOWER_MASK);
                mt[kk] = mt[kk + MT_M] ^ (y >> 1) ^ if (y & 1) != 0 { MT_MATRIX_A } else { 0 };
                kk += 1;
            }
            while kk < MT_N - 1 {
                let y = (mt[kk] & MT_UPPER_MASK) | (mt[kk + 1] & MT_LOWER_MASK);
                mt[kk] = mt[kk.wrapping_add(MT_M).wrapping_sub(MT_N)]
                    ^ (y >> 1)
                    ^ if (y & 1) != 0 { MT_MATRIX_A } else { 0 };
                kk += 1;
            }
            let y = (mt[MT_N - 1] & MT_UPPER_MASK) | (mt[0] & MT_LOWER_MASK);
            mt[MT_N - 1] = mt[MT_M - 1] ^ (y >> 1) ^ if (y & 1) != 0 { MT_MATRIX_A } else { 0 };
            self.mti = 0;
        }
        let mut y = self.mt[self.mti];
        self.mti += 1;
        y ^= y >> 11;
        y ^= (y << 7) & MT_TEMPERING_MASK_B;
        y ^= (y << 15) & MT_TEMPERING_MASK_C;
        y ^= y >> 18;
        fixup(y as f64 * 2.3283064365386963e-10)
    }

    /// One standard normal exactly as GNU's inversion default: two
    /// uniforms compose a 2^27-scaled fraction, refined through
    /// qnorm's inverse exactly as r_norm_rand's fallback branch.
    pub fn norm(&mut self) -> f64 {
        let mut u1 = self.unif();
        u1 = (BIG * u1) as i64 as f64 + self.unif();
        r_math::dist::normal::qnorm5_inner(u1 / BIG, 0.0, 1.0, true, false)
    }

    /// A uniform index in [0, dn) exactly as R_unif_index's rounding
    /// branch — rejection sampling belongs with sample's own slice.
    pub fn unif_index(&mut self, dn: f64) -> f64 {
        (dn * self.unif()).floor()
    }

    /// R_unif_index's default rejection branch exactly as GNU's rbits:
    /// 16-bit chunks assemble one uniform each until the bit width covers
    /// ceil(log2(dn)), values at or above dn rejected and redrawn. The
    /// stream consumption is one uniform per chunk exactly as random.c.
    pub fn unif_index_rejection(&mut self, dn: f64) -> f64 {
        if dn <= 0.0 {
            return 0.0;
        }
        let bits = dn.log2().ceil() as i32;
        loop {
            let mut v: u64 = 0;
            let mut n = 0;
            while n <= bits {
                let v1 = (self.unif() * 65536.0) as u64;
                v = 65536 * v + v1;
                n += 16;
            }
            let mask = (1u64 << (bits as u32)).wrapping_sub(1);
            let dv = (v & mask) as f64;
            if dn > dv {
                return dv;
            }
        }
    }
}

/// The Wichmann-Hill moduli exactly as RNG.c — the import reduction
/// and the generator advance share the one table.
pub const WH_MOD: [u32; 3] = [30269, 30307, 30323];

/// GNU's `.Random.seed` kinds word exactly as RNG.c composes it:
/// kind ordinal plus the normal/sample/binom digits.
pub fn kinds_word(heap: &Heap) -> i32 {
    let n01_inversion = 4;
    let sample_digit = if heap.rng.sample_kind_rounding { 0 } else { 1 };
    let binom_digit = if heap.math.btpe_buggy { 0 } else { 1 };
    heap.rng.kind.ordinal() + 100 * n01_inversion + 10000 * sample_digit + 100000 * binom_digit
}

/// The `.Random.seed` workspace binding exactly as GNU resolves it —
/// the true global environment frame, never the user-shadowable
/// `.GlobalEnv` symbol.
pub fn seed_binding(
    heap: &Heap,
    interner: &mut SymbolInterner,
) -> Option<(ValueId, crate::intern::SymId)> {
    let global = heap.packages.global_env_id?;
    let sym = interner.intern_symbol(".Random.seed");
    Some((global, sym))
}

/// GNU's PutRNGstate exactly — the state lattice exporting into the
/// global frame after every consumption batch, layout per kind. A
/// session without a global environment exports nothing.
pub fn sync_random_seed(heap: &mut Heap, interner: &mut SymbolInterner) {
    let Some((global, sym)) = seed_binding(heap, interner) else {
        return;
    };
    let mut values: Vec<i32> = Vec::with_capacity(626);
    values.push(kinds_word(heap));
    match heap.rng.kind {
        RngKind::MersenneTwister => {
            let (mti, words) = heap.rng.export_state();
            values.push(mti as i32);
            for w in words.iter() {
                values.push(*w as i32);
            }
        }
        RngKind::WichmannHill => {
            for w in heap.rng.wh_state().iter() {
                values.push(*w as i32);
            }
        }
    }
    let vec = heap.alloc(RObject::Integer(values));
    let _ = crate::env::define(heap, global, sym, vec);
}

/// GNU's GetRNGstate exactly — the global frame's binding importing
/// into the session stream before each consumption batch. An absent
/// binding leaves the stream untouched exactly as the first-use
/// arrangement. Every digit of the kinds word and the full per-kind
/// lattice validate before any state updates — a corrupt binding
/// errors with the stream untouched exactly as RNG.c arranges. The
/// Wichmann-Hill words reduce mod their primes before the nonzero
/// guard exactly as FixupSeeds' ordering, keeping the subsequent
/// multiplications inside unsigned range.
pub fn import_random_seed(heap: &mut Heap, interner: &mut SymbolInterner) -> Result<(), RSignal> {
    let Some((global, sym)) = seed_binding(heap, interner) else {
        return Ok(());
    };
    let Some(binding) = crate::env::lookup_in_frame(heap, global, sym) else {
        return Ok(());
    };
    let vals = match heap.object(binding.value) {
        Some(RObject::Integer(v)) => v.clone(),
        _ => return Ok(()),
    };
    if vals.len() == 1 {
        // GNU's length-one form randomizes from the clock; the pure world
        // leaves the stream untouched rather than inventing entropy.
        return Ok(());
    }
    if vals.len() < 2 {
        return Err(RSignal::Error(EvalError::Condition(
            "'.Random.seed' has wrong length".to_string(),
        )));
    }
    let kinds = vals[0];
    let kind_ord = kinds.rem_euclid(100);
    let normal_digit = (kinds / 100).rem_euclid(100);
    let sample_digit = (kinds / 10000).rem_euclid(10);
    let binom_digit = (kinds / 100000).rem_euclid(10);
    let kind = match kind_ord {
        0 => RngKind::WichmannHill,
        3 => RngKind::MersenneTwister,
        _ => {
            return Err(RSignal::Error(EvalError::Condition(
                "'.Random.seed' does not have a valid RNG kind".to_string(),
            )));
        }
    };
    // The full kinds word validates before the lattice reads — GNU's
    // normal digit enumerates the implemented generators, sample and
    // binom digits are strict flags.
    if !(0..=5).contains(&normal_digit) {
        return Err(RSignal::Error(EvalError::Condition(
            "'.Random.seed' does not have a valid RNG kind".to_string(),
        )));
    }
    if sample_digit > 1 || binom_digit > 1 {
        return Err(RSignal::Error(EvalError::Condition(
            "'.Random.seed' does not have a valid RNG kind".to_string(),
        )));
    }
    if vals.len() != 1 + kind.n_seed() {
        return Err(RSignal::Error(EvalError::Condition(
            "'.Random.seed' has wrong length".to_string(),
        )));
    }
    // Validation completes before mutation — decode the lattice fully.
    match kind {
        RngKind::MersenneTwister => {
            let mti = vals[1];
            // 625 rides the lattice legitimately — GNU's uninitialized
            // sentinel exactly as mt_genrand's first-draw seeding
            // arrangement; the pure world round-trips it rather than
            // inventing entropy at export time.
            if !(0..=625).contains(&mti) {
                return Err(RSignal::Error(EvalError::Condition(
                    "'.Random.seed' has invalid state".to_string(),
                )));
            }
            let mut words = [0u32; 624];
            for (i, w) in vals[2..].iter().enumerate() {
                words[i] = *w as u32;
            }
            heap.rng.kind = kind;
            heap.rng.sample_kind_rounding = sample_digit == 0;
            heap.math.btpe_buggy = binom_digit == 0;
            heap.rng.import_state(mti as usize, words);
        }
        RngKind::WichmannHill => {
            let mut words = [0u32; 3];
            for i in 0..3 {
                // Reduce mod the prime first exactly as RNG.c's unsigned
                // arithmetic arranges — the raw word can exceed the
                // modulus, and the reduction must precede the nonzero
                // guard or the multiplication overflows.
                let w = (vals[1 + i] as u32) % WH_MOD[i];
                words[i] = if w == 0 { 1 } else { w };
            }
            heap.rng.kind = kind;
            heap.rng.sample_kind_rounding = sample_digit == 0;
            heap.math.btpe_buggy = binom_digit == 0;
            heap.rng.import_wh(words);
        }
    }
    Ok(())
}

/// GNU's R_unif_index exactly — the sample.kind switch selecting the
/// rounding path's single uniform multiply or the rejection path's
/// bit assembly.
pub fn unif_index(heap: &mut Heap, dn: f64) -> f64 {
    if heap.rng.sample_kind_rounding {
        heap.rng.unif_index(dn)
    } else {
        heap.rng.unif_index_rejection(dn)
    }
}
