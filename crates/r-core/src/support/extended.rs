//! The 64-significand-bit long double used by the pinned Linux x86-64
//! build of R. Subtotals add signed finite binary64 inputs. Parsing also
//! needs unsigned products, quotients and the full x87 exponent range.
//! Each operation rounds to nearest with ties to even.
#![forbid(unsafe_code)]
pub const USE_EXTENDED: bool = cfg!(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
));

// Bias exponents by 1023 so binary64 conversions need no rebiasing.
const MIN_EXP: i32 = 1023 - 16382;
const SPECIAL: i32 = 1023 + 16384;

#[derive(Clone, Copy, Default)]
pub struct Extended {
    // Nonzero finite values have their highest magnitude bit at 63.
    significand: i128,
    exponent: i32,
}

impl Extended {
    const INFINITY: Self = Self {
        significand: 1,
        exponent: SPECIAL,
    };
    const NAN: Self = Self {
        significand: 0,
        exponent: SPECIAL,
    };

    /// Add a finite double, as in GNU's rsum and csum.
    pub fn add_finite(&mut self, value: f64) {
        assert!(value.is_finite());
        if value == 0.0 || self.exponent == SPECIAL {
            return;
        }
        let bits = value.to_bits();
        let mut exponent = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits << 12;
        let magnitude = if exponent == 0 {
            let shift = fraction.leading_zeros();
            exponent = -(shift as i32);
            fraction << shift
        } else {
            (1 << 63) | (fraction >> 1)
        };
        let mut term = i128::from(magnitude);
        if value.is_sign_negative() {
            term = -term;
        }
        self.add_extended(Self {
            significand: term,
            exponent,
        });
    }

    fn add_extended(&mut self, other: Self) {
        let Self {
            significand: mut term,
            mut exponent,
        } = other;
        if term == 0 {
            return;
        }
        if self.significand == 0 {
            *self = other;
            return;
        }
        if self.exponent < exponent {
            std::mem::swap(&mut self.significand, &mut term);
            std::mem::swap(&mut self.exponent, &mut exponent);
        }
        let gap = self.exponent - exponent;
        // Even immediately below a power of two, where spacing halves,
        // smaller terms beyond this gap cannot reach the rounding midpoint.
        if gap > 65 {
            return;
        }

        // Align with guard, round and sticky bits. For a near cancellation
        // (gap <= 1) the aligned smaller operand is still exact.
        let small = term.abs() << 3;
        let shifted = small >> gap;
        let sticky = i128::from((shifted << gap) != small);
        let total = (self.significand << 3) + term.signum() * (shifted | sticky);
        if total == 0 {
            *self = Self::default();
            return;
        }

        *self = Self::normalize(total.unsigned_abs(), self.exponent - 3);
        self.significand *= total.signum();
    }

    // Round (magnitude / 2^63) * 2^(exponent - 1023). Any discarded
    // remainder below the low word is represented by its sticky bit.
    fn normalize(magnitude: u128, exponent: i32) -> Self {
        if magnitude == 0 {
            return Self::default();
        }
        let shift = magnitude.leading_zeros();
        let exponent = exponent + 64 - shift as i32;
        let denorm = (MIN_EXP - exponent).max(0) as u32;
        if denorm > 64 {
            return Self::default();
        }
        let rounded = round_shift(magnitude << shift, 64 + denorm);
        if rounded == 0 {
            return Self::default();
        }
        let shift = rounded.leading_zeros() as i32 - 64;
        let exponent = exponent.max(MIN_EXP) - shift;
        if exponent >= SPECIAL {
            return Self::INFINITY;
        }
        let significand = if shift < 0 {
            rounded >> 1
        } else {
            rounded << shift
        };
        Self {
            significand: significand as i128,
            exponent,
        }
    }

    pub(super) fn from_unsigned(value: f64) -> Self {
        if value.is_infinite() {
            return Self::INFINITY;
        }
        let mut x = Self::default();
        x.add_finite(value);
        x
    }

    pub(super) fn product(self, rhs: Self) -> Self {
        debug_assert!(self.significand >= 0 && rhs.significand >= 0);
        if self.exponent == SPECIAL || rhs.exponent == SPECIAL {
            return if self.significand == 0 || rhs.significand == 0 {
                Self::NAN
            } else {
                Self::INFINITY
            };
        }
        Self::normalize(
            (self.significand as u128) * (rhs.significand as u128),
            self.exponent + rhs.exponent - 1023 - 63,
        )
    }

    pub(super) fn quotient(self, rhs: Self) -> Self {
        // The parser divides only by positive powers, possibly overflowed.
        debug_assert!(self.significand >= 0 && rhs.significand > 0);
        if rhs.exponent == SPECIAL {
            return if self.exponent == SPECIAL {
                Self::NAN
            } else {
                Self::default()
            };
        }
        if self.exponent == SPECIAL || self.significand == 0 {
            return self;
        }
        let denominator = rhs.significand as u128;
        let shift = if self.significand < rhs.significand {
            64
        } else {
            63
        };
        let numerator = (self.significand as u128) << shift;
        let quotient = numerator / denominator;
        let remainder = numerator % denominator;
        // Guard and sticky bits distinguish exact ties from larger
        // remainders even when the result is an x87 subnormal.
        let guard = u128::from(2 * remainder >= denominator);
        let sticky = u128::from(remainder != 0 && 2 * remainder != denominator);
        Self::normalize(
            (quotient << 2) | (guard << 1) | sticky,
            self.exponent - rhs.exponent + 1023 + 63 - shift - 2,
        )
    }

    /// GNU arithmetic.c myfmod/myfloor first round a binary64 quotient
    /// down, then correct using two LDOUBLE differences. Products and
    /// intermediate sums must round separately at x87 precision.
    pub fn corrected_division(x: f64, y: f64, q: f64, modulus: bool) -> f64 {
        debug_assert!(x.is_finite() && y.is_finite() && y != 0.0 && q.is_finite());
        let divisor = Self::from_unsigned(y.abs());
        let multiply = |factor: Self| {
            let mut result = factor.abs().product(divisor);
            if (factor.significand < 0) != y.is_sign_negative() {
                result.significand = -result.significand;
            }
            result
        };
        let mut quotient = Self::default();
        quotient.add_finite(q.floor());
        let mut remainder = multiply(quotient);
        remainder.significand = -remainder.significand;
        remainder.add_finite(x);
        let mut correction = remainder.abs().quotient(divisor);
        if (remainder.significand < 0) != y.is_sign_negative() {
            correction.significand = -correction.significand;
        }
        correction = correction.floor();
        if modulus {
            let mut product = multiply(correction);
            product.significand = -product.significand;
            remainder.add_extended(product);
            remainder.to_f64(false)
        } else {
            quotient.add_extended(correction);
            quotient.to_f64(false)
        }
    }

    fn divided_by_count(self, count: usize) -> Self {
        if count == 0 {
            return Self::NAN;
        }
        let mut result = self.abs().quotient(Self::from_unsigned(count as f64));
        result.significand *= self.significand.signum();
        result
    }

    /// GNU array.c divides its LDOUBLE margin total before conversion.
    pub fn mean(self, count: usize) -> f64 {
        self.divided_by_count(count).to_f64(false)
    }

    /// GNU summary.c real_mean performs the correction in LDOUBLE too.
    /// Leave non-finite inputs to the caller's ordered NaN handling.
    pub fn corrected_mean(values: &[f64]) -> Option<f64> {
        let n = values.len();
        if n == 0 {
            return Some(f64::NAN);
        }
        let mut total = Self::default();
        for &value in values {
            if !value.is_finite() {
                return None;
            }
            total.add_finite(value);
        }
        let rescale = !total.to_f64(false).is_finite();
        let mut mean = if rescale {
            let mut scaled = Self::default();
            for &value in values {
                scaled.add_finite(value / n as f64);
            }
            scaled
        } else {
            total.divided_by_count(n)
        };
        if mean.to_f64(false).is_finite() {
            let mut negative_mean = mean;
            negative_mean.significand = -negative_mean.significand;
            let mut correction = Self::default();
            for &value in values {
                let mut delta = negative_mean;
                delta.add_finite(value);
                correction.add_extended(if rescale {
                    delta.divided_by_count(n)
                } else {
                    delta
                });
            }
            mean.add_extended(if rescale {
                correction
            } else {
                correction.divided_by_count(n)
            });
        }
        Some(mean.to_f64(false))
    }

    fn abs(mut self) -> Self {
        self.significand = self.significand.abs();
        self
    }

    fn floor(self) -> Self {
        let shift = 1023 + 63 - self.exponent;
        if shift <= 0 || self.significand == 0 {
            return self;
        }
        if shift >= 64 {
            let mut rounded = Self::default();
            if self.significand < 0 {
                rounded.add_finite(-1.0);
            }
            return rounded;
        }
        // Arithmetic right shift rounds negative values toward -infinity.
        let integer = (self.significand >> shift) << shift;
        let mut rounded = Self::normalize(integer.unsigned_abs(), self.exponent);
        rounded.significand *= integer.signum();
        rounded
    }

    /// Convert to double. GNU rsum and decimal R_strtod5 explicitly check
    /// against DBL_MAX before casting. Hexadecimal input and csum do not.
    pub fn to_f64(self, check_range: bool) -> f64 {
        if self.exponent == SPECIAL && self.significand == 0 {
            return f64::NAN;
        }
        let sign = u64::from(self.significand < 0) << 63;
        let magnitude = self.significand.unsigned_abs();
        let bits = if self.exponent <= 0 {
            round_shift(magnitude, (12 - self.exponent) as u32) as u64
        } else if self.exponent > 2046
            || (check_range && self.exponent == 2046 && magnitude > u128::from(u64::MAX << 11))
        {
            f64::INFINITY.to_bits()
        } else {
            ((self.exponent as u64 - 1) << 52) + round_shift(magnitude, 11) as u64
        };
        f64::from_bits(sign | bits)
    }
}

fn round_shift(magnitude: u128, shift: u32) -> u128 {
    if shift > 128 {
        return 0;
    }
    let high = magnitude.checked_shr(shift).unwrap_or(0);
    let low = magnitude << (128 - shift);
    let half = 1 << 127;
    high + u128::from(low > half || (low == half && high & 1 != 0))
}

#[cfg(test)]
mod tests {
    use super::Extended;

    #[test]
    fn means_retain_extended_precision_until_conversion() {
        let x = [1.2, 2.1, 1.7, 2.8, 3.2, 2.6, 3.4, 2.9, 3.8, 3.1];
        assert_eq!(Extended::corrected_mean(&x), Some(2.68));
        for v in [f64::MAX, -f64::MAX] {
            assert_eq!(Extended::corrected_mean(&[v, v]), Some(v));
        }
        assert_eq!(Extended::corrected_mean(&[f64::INFINITY]), None);
        assert_eq!(Extended::corrected_mean(&[f64::NAN]), None);
        let mut total = Extended::default();
        for value in [1e16, 1., -1e16] {
            total.add_finite(value);
        }
        assert_eq!(total.mean(3), 1. / 3.);
        assert!(total.mean(0).is_nan());
    }

    #[test]
    fn rounded_products_and_negative_corrections_use_x87_precision() {
        for (x, y, expected_mod, expected_floor) in [
            (1.0, 0.1, 0.09999999999999995, 9.0),
            (-1., 0.1, 5.551115123125783e-17, -10.0),
            (5., -3., -1., -2.),
            (2_f64.powi(63), 3., 2., (2_f64.powi(63) / 3.).floor()),
            (2_f64.powi(66), 3., 1., (2_f64.powi(66) / 3.).floor()),
        ] {
            let q = x / y;
            assert_eq!(Extended::corrected_division(x, y, q, true), expected_mod);
            assert_eq!(Extended::corrected_division(x, y, q, false), expected_floor);
        }
    }
}
