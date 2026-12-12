//! Session-owned random streams. Seed layout and algorithms follow GNU R's
//! src/main/RNG.c and src/library/base/R/TAOCP.R.

use crate::eval::{EvalError, RSignal};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;
use r_math::rng::NormalKind;

/// GNU's fixup: uniforms never land exactly on 0 or 1.
fn fixup(x: f64) -> f64 {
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

const KT_MASK: u32 = (1 << 30) - 1;
const M1: u32 = 4_294_967_087;
const M2: u32 = 4_294_944_443;
const I2_32M1: f64 = 2.328306437080797e-10;

/// Ordinals in Random.h. Kind 5 needs a dynamically loaded user generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum RngKind {
    WichmannHill = 0,
    MarsagliaMulticarry = 1,
    SuperDuper = 2,
    MersenneTwister = 3,
    KnuthTaocp = 4,
    KnuthTaocp2002 = 6,
    LEcuyerCmrg = 7,
}

impl RngKind {
    pub fn ordinal(self) -> i32 {
        self as i32
    }
    pub fn from_ordinal(i: i32) -> Option<Self> {
        Some(match i {
            0 => Self::WichmannHill,
            1 => Self::MarsagliaMulticarry,
            2 => Self::SuperDuper,
            3 => Self::MersenneTwister,
            4 => Self::KnuthTaocp,
            6 => Self::KnuthTaocp2002,
            7 => Self::LEcuyerCmrg,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::WichmannHill => "Wichmann-Hill",
            Self::MarsagliaMulticarry => "Marsaglia-Multicarry",
            Self::SuperDuper => "Super-Duper",
            Self::MersenneTwister => "Mersenne-Twister",
            Self::KnuthTaocp => "Knuth-TAOCP",
            Self::KnuthTaocp2002 => "Knuth-TAOCP-2002",
            Self::LEcuyerCmrg => "L'Ecuyer-CMRG",
        }
    }
    fn knuth(self) -> bool {
        matches!(self, Self::KnuthTaocp | Self::KnuthTaocp2002)
    }
    pub fn n_seed(self) -> usize {
        match self {
            Self::WichmannHill => 3,
            Self::MarsagliaMulticarry | Self::SuperDuper => 2,
            Self::MersenneTwister => MT_N + 1,
            Self::KnuthTaocp | Self::KnuthTaocp2002 => 101,
            Self::LEcuyerCmrg => 6,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PureRng {
    /// GNU's sample.kind state — false is Rejection (the default since
    /// R 3.6.0), true the legacy Rounding branch of walker sampling.
    /// Lives session-locally exactly as the generator state does.
    pub sample_kind_rounding: bool,
    words: [u32; MT_N],
    cursor: usize,

    pub kind: RngKind,
    pub normal_kind: NormalKind,
    // GNU deliberately keeps the second variate outside .Random.seed.
    box_muller_spare: f64,
}

impl Default for PureRng {
    fn default() -> Self {
        PureRng {
            sample_kind_rounding: false,
            words: [0; MT_N],
            cursor: MT_N + 1,

            kind: RngKind::MersenneTwister,
            normal_kind: NormalKind::Inversion,
            box_muller_spare: 0.,
        }
    }
}

impl PureRng {
    /// GNU's mt_sgenrand: the 69069 interleave filling the words.
    fn sgenrand(&mut self, seed: u32) {
        let mut s = seed;
        for word in self.words.iter_mut() {
            *word = s & 0xffff0000;
            s = 69069u32.wrapping_mul(s).wrapping_add(1);
            *word |= (s & 0xffff0000) >> 16;
            s = 69069u32.wrapping_mul(s).wrapping_add(1);
        }
    }

    /// Raw Mersenne-Twister state, with 625 denoting lazy initialization.
    pub fn export_state(&self) -> (usize, [u32; MT_N]) {
        (self.cursor, self.words)
    }

    pub fn import_state(&mut self, mti: usize, words: [u32; MT_N]) {
        self.words = words;
        self.cursor = mti;
    }

    pub fn wh_state(&self) -> [u32; 3] {
        [self.words[0], self.words[1], self.words[2]]
    }

    pub fn import_wh(&mut self, words: [u32; 3]) {
        self.words[..3].copy_from_slice(&words);
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.box_muller_spare = 0.;
        let mut s = seed as u32;
        let mut next = || {
            s = s.wrapping_mul(69069).wrapping_add(1);
            s
        };
        for _ in 0..50 {
            next();
        }
        if self.kind.knuth() {
            self.knuth_start(s % 1_073_741_821);
            return;
        }
        let mut count = self.kind.n_seed();
        if self.kind == RngKind::MersenneTwister {
            next(); // The historical fill includes the cursor before FixupSeeds resets it.
            count -= 1;
            self.cursor = MT_N;
        }
        for w in &mut self.words[..count] {
            *w = next();
            while self.kind == RngKind::LEcuyerCmrg && *w >= M2 {
                *w = next();
            }
        }
        self.fixup_seeds();
    }

    fn fixup_seeds(&mut self) {
        let w = &mut self.words;
        match self.kind {
            RngKind::WichmannHill => {
                for (word, m) in w.iter_mut().zip(WH_MOD) {
                    *word = (*word % m).max(1);
                }
            }
            RngKind::MarsagliaMulticarry => {
                w[0] = w[0].max(1);
                w[1] = w[1].max(1);
            }
            RngKind::SuperDuper => {
                w[0] = w[0].max(1);
                w[1] |= 1;
            }
            RngKind::MersenneTwister => {
                if self.cursor == 0 {
                    self.cursor = MT_N;
                }
            }
            RngKind::KnuthTaocp | RngKind::KnuthTaocp2002 => {
                if self.cursor == 0 {
                    self.cursor = 100;
                }
            }
            RngKind::LEcuyerCmrg => {}
        }
    }

    /// Both TAOCP variants share the subtractive recurrence. The 1997
    /// polynomial reduction only subtracts odd terms, unlike the 2002 update.
    fn knuth_start(&mut self, seed: u32) {
        let modern = self.kind == RngKind::KnuthTaocp2002;
        let mut x = [0u32; 199];
        let mut ss = (seed + 2) & !1;
        for word in &mut x[..100] {
            *word = ss;
            ss *= 2;
            if ss > KT_MASK {
                ss -= KT_MASK - 1;
            }
        }
        x[1] += 1;
        ss = seed;
        let mut t = 69;
        while t > 0 {
            for j in (1..100).rev() {
                x[2 * j] = x[j];
                if modern {
                    x[2 * j - 1] = 0;
                }
            }
            if !modern {
                for j in (64..=198).rev().step_by(2) {
                    x[199 - j] = x[j] & !1;
                }
            }
            for j in (100..199).rev() {
                if modern || x[j] & 1 != 0 {
                    x[j - 63] = x[j - 63].wrapping_sub(x[j]) & KT_MASK;
                    x[j - 100] = x[j - 100].wrapping_sub(x[j]) & KT_MASK;
                }
            }
            if ss & 1 != 0 {
                x.copy_within(0..100, 1);
                x[0] = x[100];
                if modern || x[100] & 1 != 0 {
                    x[37] = x[37].wrapping_sub(x[100]) & KT_MASK;
                }
            }
            if ss != 0 {
                ss >>= 1;
            } else {
                t -= 1;
            }
        }
        self.words[..100].copy_from_slice(&x[..100]);
        self.words[..100].rotate_left(37);
        if modern {
            for _ in 0..10 {
                self.knuth_advance(199);
            }
        }
        self.cursor = 100;
    }

    /// ran_array discards its output and retains only the last 100 words.
    /// Advance that rolling window in place, then restore canonical order.
    fn knuth_advance(&mut self, n: usize) {
        let w = &mut self.words[..100];
        for j in 0..n {
            w[j % 100] = w[j % 100].wrapping_sub(w[(j + 63) % 100]) & KT_MASK;
        }
        w.rotate_left(n % 100);
    }

    pub fn unif(&mut self) -> f64 {
        let w = &mut self.words;
        match self.kind {
            RngKind::MersenneTwister => self.mt_draw(),
            RngKind::WichmannHill => {
                let mut sum = 0.;
                for ((word, m), a) in w.iter_mut().zip(WH_MOD).zip([171, 172, 170]) {
                    *word = word.wrapping_mul(a) % m;
                    sum += *word as f64 / m as f64;
                }
                fixup(sum.fract())
            }
            RngKind::MarsagliaMulticarry => {
                w[0] = 36969 * (w[0] & 65535) + (w[0] >> 16);
                w[1] = 18000 * (w[1] & 65535) + (w[1] >> 16);
                fixup(((w[0] << 16) ^ (w[1] & 65535)) as f64 * I2_32M1)
            }
            RngKind::SuperDuper => {
                w[0] ^= w[0] >> 15;
                w[0] ^= w[0] << 17;
                w[1] = w[1].wrapping_mul(69069);
                fixup((w[0] ^ w[1]) as f64 * I2_32M1)
            }
            RngKind::KnuthTaocp | RngKind::KnuthTaocp2002 => {
                if self.cursor >= 100 {
                    self.knuth_advance(1009);
                    self.cursor = 0;
                }
                let word = self.words[self.cursor];
                self.cursor += 1;
                fixup(word as f64 * 9.31322574615479e-10)
            }
            RngKind::LEcuyerCmrg => {
                let p1 = (1403580 * w[1] as i64 - 810728 * w[0] as i64).rem_euclid(M1 as i64);
                let p2 = (527612 * w[5] as i64 - 1370589 * w[3] as i64).rem_euclid(M2 as i64);
                w.copy_within(1..6, 0);
                w[2] = p1 as u32;
                w[5] = p2 as u32;
                let diff = if p1 > p2 {
                    p1 - p2
                } else {
                    p1 - p2 + M1 as i64
                };
                diff as f64 * 2.328_306_549_295_728e-10
            }
        }
    }

    fn mt_draw(&mut self) -> f64 {
        if self.cursor >= MT_N {
            if self.cursor == MT_N + 1 {
                self.sgenrand(4357);
            }
            let mt = &mut self.words;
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
            self.cursor = 0;
        }
        let mut y = self.words[self.cursor];
        self.cursor += 1;
        y ^= y >> 11;
        y ^= (y << 7) & MT_TEMPERING_MASK_B;
        y ^= (y << 15) & MT_TEMPERING_MASK_C;
        y ^= y >> 18;
        fixup(y as f64 * 2.3283064365386963e-10)
    }

    pub fn set_normal_kind(&mut self, kind: NormalKind) {
        if kind == NormalKind::BoxMuller {
            self.box_muller_spare = 0.;
        }
        self.normal_kind = kind;
    }

    pub fn norm(&mut self) -> f64 {
        let mut spare = self.box_muller_spare;
        let draw = self.normal_kind.draw(&mut spare, || self.unif());
        self.box_muller_spare = spare;
        draw
    }

    /// A uniform index in [0, dn) exactly as R_unif_index's rounding
    /// branch — rejection sampling belongs with sample's own slice.
    pub fn unif_index(&mut self, dn: f64) -> f64 {
        let cut = if self.kind.knuth() {
            33554431.
        } else {
            i32::MAX as f64
        };
        let u = if dn > cut {
            ((33554432. * self.unif()).floor() + self.unif()) / 33554432.
        } else {
            self.unif()
        };
        (dn * u).floor()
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

impl r_math::rng::RandomSource for PureRng {
    fn unif(&mut self) -> f64 {
        self.unif()
    }
    fn norm(&mut self) -> f64 {
        self.norm()
    }
}

/// The Wichmann-Hill moduli exactly as RNG.c — the import reduction
/// and the generator advance share the one table.
pub const WH_MOD: [u32; 3] = [30269, 30307, 30323];

/// GNU's `.Random.seed` kinds word exactly as RNG.c composes it:
/// kind ordinal plus the normal/sample/binom digits.
pub fn kinds_word(heap: &Heap) -> i32 {
    let sample_digit = if heap.rng.sample_kind_rounding { 0 } else { 1 };
    let binom_digit = if heap.math.btpe_buggy { 0 } else { 1 };
    heap.rng.kind.ordinal()
        + 100 * heap.rng.normal_kind as i32
        + 10000 * sample_digit
        + 100000 * binom_digit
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
    let rng = &heap.rng;
    let mut values = Vec::with_capacity(1 + rng.kind.n_seed());
    values.push(kinds_word(heap));
    let n = match rng.kind {
        RngKind::MersenneTwister => {
            values.push(rng.cursor as i32);
            MT_N
        }
        RngKind::KnuthTaocp | RngKind::KnuthTaocp2002 => 100,
        kind => kind.n_seed(),
    };
    values.extend(rng.words[..n].iter().map(|&w| w as i32));
    if rng.kind.knuth() {
        values.push(rng.cursor as i32);
    }
    let vec = heap.alloc(RObject::Integer(values));
    let _ = crate::env::define(heap, global, sym, vec);
}

/// set.seed reads the prior kinds without requiring the discarded body.
pub fn import_seed_kinds(heap: &mut Heap, interner: &mut SymbolInterner) {
    let Some((global, sym)) = seed_binding(heap, interner) else {
        return;
    };
    let Some(binding) = crate::env::lookup_in_frame(heap, global, sym) else {
        return;
    };
    let Some(RObject::Integer(vals)) = heap.object(binding.value) else {
        return;
    };
    let Some((kind, normal, rounding, buggy)) = vals.first().copied().and_then(decode_kinds) else {
        return;
    };
    heap.rng.kind = kind;
    heap.rng.normal_kind = normal;
    heap.rng.sample_kind_rounding = rounding;
    heap.math.btpe_buggy = buggy;
}

fn decode_kinds(kinds: i32) -> Option<(RngKind, NormalKind, bool, bool)> {
    if !(0..=111000).contains(&kinds) || kinds / 10000 % 10 > 1 {
        return None;
    }
    Some((
        RngKind::from_ordinal(kinds % 100)?,
        NormalKind::from_ordinal(kinds / 100 % 100)?,
        kinds / 10000 % 10 == 0,
        kinds / 100000 == 0,
    ))
}

/// Validate the complete seed before changing the active generator.
pub fn import_random_seed(heap: &mut Heap, interner: &mut SymbolInterner) -> Result<(), RSignal> {
    let Some((global, sym)) = seed_binding(heap, interner) else {
        return Ok(());
    };
    let Some(binding) = crate::env::lookup_in_frame(heap, global, sym) else {
        return Ok(());
    };
    let Some(RObject::Integer(vals)) = heap.object(binding.value) else {
        return Ok(());
    };
    let error = |message: &str| RSignal::Error(EvalError::Condition(message.to_string()));
    let length_error = || error("'.Random.seed' has wrong length");
    let invalid = || error("'.Random.seed' does not have a valid RNG kind");
    let kinds = *vals.first().ok_or_else(length_error)?;
    let (kind, normal, rounding, buggy) = decode_kinds(kinds).ok_or_else(invalid)?;
    let mut words = [0; MT_N];
    let mut cursor = 0;
    let mut reseed = vals.len() == 1;
    if !reseed {
        let state = vals.get(1..=kind.n_seed()).ok_or_else(length_error)?;
        let body = match kind {
            RngKind::MersenneTwister => {
                cursor = state[0] as usize;
                if cursor > MT_N + 1 {
                    return Err(error("'.Random.seed' has invalid state"));
                }
                &state[1..]
            }
            RngKind::KnuthTaocp | RngKind::KnuthTaocp2002 => {
                cursor = (state[100] as usize).min(100);
                &state[..100]
            }
            _ => state,
        };
        for (word, &raw) in words.iter_mut().zip(body) {
            *word = raw as u32;
        }
        reseed = match kind {
            RngKind::MersenneTwister => cursor != MT_N + 1 && words.iter().all(|&w| w == 0),
            RngKind::KnuthTaocp | RngKind::KnuthTaocp2002 => words[..100].iter().all(|&w| w == 0),
            RngKind::LEcuyerCmrg => {
                words[..3].iter().all(|&w| w == 0)
                    || words[..3].iter().any(|&w| w >= M1)
                    || words[3..6].iter().any(|&w| w >= M2)
            }
            _ => false,
        };
    }
    heap.rng.kind = kind;
    heap.rng.normal_kind = normal;
    heap.rng.sample_kind_rounding = rounding;
    heap.math.btpe_buggy = buggy;
    if reseed {
        // No system clock or host entropy in the pure runtime. Use the same
        // deterministic fallback as an uninitialized Mersenne-Twister stream.
        heap.rng.set_seed(4357);
    } else {
        heap.rng.import_state(cursor, words);
        heap.rng.fixup_seeds();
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
