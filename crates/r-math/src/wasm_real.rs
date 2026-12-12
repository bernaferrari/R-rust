//! Range-reduced real functions for the bare Wasm exponential and incomplete
//! beta tails. A one-bit error in exp or log can be amplified when forming
//! the complementary probability, or change the last Newton step in qbeta.
use std::f64::consts::{LOG2_E, SQRT_2};

// ln(2) split after 32 significant bits. The high part times every integer
// exponent in range is exact. The low part is the residual rounded to f64.
const LN2_HI: f64 = 0.6931471803691238;
const LN2_LO: f64 = 1.9082149292705877e-10;

/// On the normal range, reduce to |r| <= log(2)/32. Keep the original
/// backend at the boundaries so that overflow, subnormals and non-finite
/// values retain its semantics.
pub fn exp(x: f64) -> f64 {
    if !(-707.0..=709.0).contains(&x) {
        return x.exp();
    }
    // For j in 0..16, the nearest double to 2^(j/16) and the residual
    // after subtracting it, evaluated with 160 decimal digits.
    const POWERS: [(f64, f64); 16] = [
        (1.0, 0.0),
        (1.0442737824274138, 8.551889705537965e-17),
        (1.0905077326652577, -3.046782079812471e-17),
        (1.1387886347566916, 8.912812676025408e-17),
        (1.189207115002721, 3.982015231465646e-17),
        (1.241857812073484, 4.658027591836937e-17),
        (1.2968395546510096, 2.5382502794888315e-17),
        (1.3542555469368927, 7.70094837980299e-17),
        (SQRT_2, -9.667293313452913e-17),
        (1.4768261459394993, -3.483994556892796e-17),
        (1.5422108254079407, 7.949834809697621e-17),
        (1.6104903319492543, 2.4707192569797888e-17),
        (1.681792830507429, 8.199010020581497e-17),
        (1.7562521603732995, 2.960140695448873e-17),
        (1.8340080864093424, 3.283107224245627e-17),
        (1.9152065613971474, -1.0619946056195963e-16),
    ];
    let k = (x * (16.0 * LOG2_E)).round();
    let hi = x - k * (LN2_HI / 16.0);
    let lo = -k * (LN2_LO / 16.0);
    let r = hi + lo;
    let reduction_error = (hi - r) + lo;

    // exp(r) = 1 + r + r^2 * (1/2! + r/3! + ...). The omitted terms
    // are smaller than 2e-26 on the reduced interval.
    let mut tail = 1.0 / 3_628_800.0;
    for factorial in [362_880.0, 40_320.0, 5_040.0, 720.0, 120.0, 24.0, 6.0, 2.0] {
        tail = tail * r + 1.0 / factorial;
    }
    let k = k as i32;
    let (base, residual) = POWERS[k.rem_euclid(16) as usize];
    let leading = base + base * r;
    // Recover both rounding errors in the leading terms before the
    // final addition. The multiplication by 2^floor(k/16) is exact.
    let remainder = base.mul_add(r, base - leading);
    let correction = remainder
        + (base * r * r * tail + (residual + base * reduction_error) * (1.0 + r + r * r * tail));
    let scale = f64::from_bits(((k.div_euclid(16) + 1023) as u64) << 52);
    (leading + correction) * scale
}

pub(crate) fn log(x: f64) -> f64 {
    if !x.is_normal() || x < 0.0 {
        return x.ln();
    }
    // x = 2^n m, 1/sqrt(2) <= m <= sqrt(2). Subtracting one from m
    // is exact, including when x is only one ulp away from one.
    let bits = x.to_bits();
    let mut n = (bits >> 52) as i32 - 1023;
    let mut m = f64::from_bits((bits & ((1 << 52) - 1)) | (1023 << 52));
    if m > SQRT_2 {
        m *= 0.5;
        n += 1;
    }
    let p = m - 1.0;
    let q = m + 1.0;
    let q_error = (2.0 - q) + p;
    let z = p / q;
    let z_error = ((-z).mul_add(q, p) - q_error * z) / q;
    // log(m) = 2 atanh(z), |z| < 0.172. The first-order correction
    // for the rounded quotient is z_error/(1-z^2).
    let v = z * z;
    let mut tail = 1.0 / 23.0;
    for i in (1..11).rev() {
        tail = tail * v + 1.0 / f64::from(2 * i + 1);
    }
    let hi = f64::from(n) * LN2_HI;
    let leading = hi + 2.0 * z;
    let remainder = (hi - leading) + 2.0 * z;
    leading + (remainder + (f64::from(n) * LN2_LO + 2.0 * (z_error / (1.0 - v) + z * v * tail)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_functions_match_independent_mpfr_controls() {
        // MPFR at 200 bits, rounded to binary64 with ties to even.
        for (x, y, exp_bits, log_bits) in [
            (-707.0, 0.125, 0x003029ade2342558, 0xc000a2b23f3bab73),
            (
                -32.38544233687769,
                0.75,
                0x3d03655c755a0c7d,
                0xbfd269621134db92,
            ),
            (-0.0625, 1.05078125, 0x3fee0fabfbc702a4, 0x3fa95c830ec8e3eb),
            (0.0625, 1.09765625, 0x3ff1082b577d34ed, 0x3fb7da766d7b12cd),
            (
                0.2109375,
                1.0000000000000002,
                0x3ff3c1e2876834aa,
                0x3cafffffffffffff,
            ),
            (
                0.3515625,
                0.9999999999999999,
                0x3ff6bd96fdd034a2,
                0xbca0000000000000,
            ),
            (0.63671875, 2.0, 0x3ffe3e89eb8a75e6, 0x3fe62e42fefa39ef),
            (1.556640625, 1e-300, 0x4012f8b0a8d6149b, 0xc085963447f87fb5),
            (709.0, 1e+300, 0x7fdd422d2be5dc9b, 0x4085963447f87fb5),
        ] {
            assert_eq!(exp(x).to_bits(), exp_bits);
            assert_eq!(log(y).to_bits(), log_bits);
        }
    }

    #[test]
    fn preserve_range_and_domain_boundaries() {
        for x in [
            f64::NEG_INFINITY,
            -1_000.0,
            -745.0,
            -708.0,
            710.0,
            f64::INFINITY,
        ] {
            assert_eq!(exp(x).to_bits(), x.exp().to_bits());
        }
        assert_eq!(exp(-0.0), 1.0);
        assert_eq!(log(1.0).to_bits(), 0);
        assert_eq!(log(-0.0), f64::NEG_INFINITY);
        assert_eq!(log(f64::from_bits(1)), f64::from_bits(1).ln());
        assert!(log(-1.0).is_nan());
        assert!(log(f64::NAN).is_nan());
        assert!(exp(f64::NAN).is_nan());
    }
}
