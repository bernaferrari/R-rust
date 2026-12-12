//! GNU R src/nmath/snorm.c. The normal method and Box-Muller spare
//! belong to the caller's stream, including when used inside other samplers.
use crate::sysmath::{exp, log, nmath_madd as madd, sqrt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum NormalKind {
    BuggyKindermanRamage = 0,
    AhrensDieter = 1,
    BoxMuller = 2,
    Inversion = 4,
    KindermanRamage = 5,
}

impl NormalKind {
    pub fn from_ordinal(i: i32) -> Option<Self> {
        Some(match i {
            0 => Self::BuggyKindermanRamage,
            1 => Self::AhrensDieter,
            2 => Self::BoxMuller,
            4 => Self::Inversion,
            5 => Self::KindermanRamage,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::BuggyKindermanRamage => "Buggy Kinderman-Ramage",
            Self::AhrensDieter => "Ahrens-Dieter",
            Self::BoxMuller => "Box-Muller",
            Self::Inversion => "Inversion",
            Self::KindermanRamage => "Kinderman-Ramage",
        }
    }
    pub fn draw(self, keep: &mut f64, mut unif: impl FnMut() -> f64) -> f64 {
        match self {
            Self::Inversion => inversion(&mut unif),
            Self::BoxMuller => {
                if *keep != 0. {
                    return std::mem::take(keep);
                }
                let theta = std::f64::consts::TAU * unif();
                let r = sqrt(-2. * log(unif())) + 10. * f64::MIN_POSITIVE;
                let (s, c) = theta.sin_cos();
                *keep = r * s;
                r * c
            }
            Self::AhrensDieter => ahrens_dieter(unif),
            Self::BuggyKindermanRamage | Self::KindermanRamage => {
                kinderman_ramage(unif, self == Self::BuggyKindermanRamage)
            }
        }
    }
}

pub(super) fn inversion(unif: &mut (impl FnMut() -> f64 + ?Sized)) -> f64 {
    const BIG: f64 = 134217728.;
    let u = (BIG * unif()) as i64 as f64 + unif();
    crate::dist::normal::qnorm5_inner(u / BIG, 0., 1., true, false)
}

fn ahrens_dieter(mut unif: impl FnMut() -> f64) -> f64 {
    const A: [f64; 32] = [
        0.0000000, 0.03917609, 0.07841241, 0.1177699, 0.1573107, 0.19709910, 0.23720210, 0.2776904,
        0.3186394, 0.36012990, 0.40225010, 0.4450965, 0.4887764, 0.53340970, 0.57913220, 0.6260990,
        0.6744898, 0.72451440, 0.77642180, 0.8305109, 0.8871466, 0.94678180, 1.00999000, 1.0775160,
        1.1503490, 1.22985900, 1.31801100, 1.4177970, 1.5341210, 1.67594000, 1.86273200, 2.1538750,
    ];
    const D: [f64; 31] = [
        0.0000000, 0.0000000, 0.0000000, 0.0000000, 0.0000000, 0.2636843, 0.2425085, 0.2255674,
        0.2116342, 0.1999243, 0.1899108, 0.1812252, 0.1736014, 0.1668419, 0.1607967, 0.1553497,
        0.1504094, 0.1459026, 0.1417700, 0.1379632, 0.1344418, 0.1311722, 0.1281260, 0.1252791,
        0.1226109, 0.1201036, 0.1177417, 0.1155119, 0.1134023, 0.1114027, 0.1095039,
    ];
    const T: [f64; 31] = [
        7.673828e-4,
        0.002306870,
        0.003860618,
        0.005438454,
        0.007050699,
        0.008708396,
        0.010423570,
        0.012209530,
        0.014081250,
        0.016055790,
        0.018152900,
        0.020395730,
        0.022811770,
        0.025434070,
        0.028302960,
        0.031468220,
        0.034992330,
        0.038954830,
        0.043458780,
        0.048640350,
        0.054683340,
        0.061842220,
        0.070479830,
        0.081131950,
        0.094624440,
        0.112300100,
        0.136498000,
        0.171688600,
        0.227624100,
        0.330498000,
        0.584703100,
    ];
    const H: [f64; 31] = [
        0.03920617, 0.03932705, 0.03950999, 0.03975703, 0.04007093, 0.04045533, 0.04091481,
        0.04145507, 0.04208311, 0.04280748, 0.04363863, 0.04458932, 0.04567523, 0.04691571,
        0.04833487, 0.04996298, 0.05183859, 0.05401138, 0.05654656, 0.05953130, 0.06308489,
        0.06737503, 0.07264544, 0.07926471, 0.08781922, 0.09930398, 0.11555990, 0.14043440,
        0.18361420, 0.27900160, 0.70104740,
    ];

    let mut u = unif();
    let sign = if u > 0.5 { -1. } else { 1. };
    u = (u + u - if sign < 0. { 1. } else { 0. }) * 32.;
    let i = (u as usize).min(31);
    if i != 0 {
        let mut v = u - i as f64;
        let a = A[i - 1];
        while v <= T[i - 1] {
            let w = unif() * (A[i] - a);
            let mut threshold = (w * 0.5 + a) * w;
            loop {
                if v > threshold {
                    return sign * (a + w);
                }
                u = unif();
                if v < u {
                    break;
                }
                threshold = u;
                v = unif();
            }
            v = unif();
        }
        let w = (v - T[i - 1]) * H[i - 1];
        return sign * (a + w);
    }
    let mut j = 5;
    let mut a = A[31];
    u *= 2.;
    // A uniform below the tabulated tail must never index past D.
    while u < 1. && j + 1 < D.len() {
        a += D[j];
        j += 1;
        u *= 2.;
    }
    u = (u - 1.).max(0.);
    loop {
        let w = u * D[j];
        let mut threshold = (w * 0.5 + a) * w;
        loop {
            let v = unif();
            if v > threshold {
                return sign * (a + w);
            }
            u = unif();
            if v < u {
                break;
            }
            threshold = u;
        }
        u = unif();
    }
}

fn kinderman_ramage(mut unif: impl FnMut() -> f64, legacy: bool) -> f64 {
    const A: f64 = 2.216035867166471;
    let u = unif();
    if u < 0.884070402298758 {
        let scale = if legacy {
            1.13113163544180
        } else {
            1.131_131_635_444_18
        };
        return A * (madd(scale, u, unif()) - 1.);
    }
    if u >= 0.973310954173898 {
        loop {
            let v = unif();
            let t = A * A - 2. * log(unif());
            if v * v < A * A / t {
                return if u < 0.986655477086949 {
                    sqrt(t)
                } else {
                    -sqrt(t)
                };
            }
        }
    }
    // Envelope parameters for regions 3, 2, and 1. The legacy version
    // skips region 1's negative check and density test.
    let (offset, slope, cut, weight) = if u >= 0.958720824790463 {
        (
            A,
            -0.630834801921960,
            0.755591531667601,
            Some(0.034240503750111),
        )
    } else if u >= 0.911312780288703 {
        (
            0.479727404222441,
            1.105_473_661_022_07,
            0.872834976671790,
            Some(0.049264496373128),
        )
    } else {
        (
            0.479727404222441,
            -0.595507138015940,
            0.805577924423817,
            (!legacy).then_some(0.053377549506886),
        )
    };
    loop {
        let v = unif();
        let w = unif();
        let t = madd(slope, v.min(w), offset);
        if !legacy && t < 0. {
            continue;
        }
        if v.max(w) <= cut
            || weight.is_some_and(|c| {
                c * (v - w).abs()
                    <= madd(
                        0.398942280401433,
                        exp(-t * t / 2.),
                        -0.180025191068563 * (A - t),
                    )
            })
        {
            return if v < w { t } else { -t };
        }
    }
}
