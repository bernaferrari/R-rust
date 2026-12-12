// GNU src/main/summary.c::rsum accumulates each real argument in LDOUBLE,
// then converts its subtotal to double. Linux x86-64 uses the x87 format.
// A compensated sum would retain bits that x87 rounds away on each addition.
use r_core::object::{NA_REAL_BITS, RComplex};
use r_core::support::extended::{Extended, USE_EXTENDED as EXTENDED};

pub(super) fn sum_real(values: &[f64], na_rm: bool) -> f64 {
    real_subtotal::<EXTENDED>(values, na_rm)
}

pub(super) fn sum_complex(values: &[RComplex], na_rm: bool) -> RComplex {
    complex_subtotal::<EXTENDED>(values, na_rm)
}

#[derive(Default)]
struct Sum<const WIDE: bool> {
    finite: Extended,
    ordinary: f64,
}

impl<const WIDE: bool> Sum<WIDE> {
    fn add(&mut self, value: f64) {
        if WIDE && value.is_finite() {
            if value != 0.0 {
                self.finite.add_finite(value);
            }
        } else {
            self.ordinary += value;
        }
    }

    fn finish(&self, check_range: bool) -> f64 {
        if WIDE && self.ordinary.is_finite() {
            self.finite.to_f64(check_range)
        } else {
            self.ordinary
        }
    }
}

fn complex_subtotal<const WIDE: bool>(values: &[RComplex], na_rm: bool) -> RComplex {
    let mut real = Sum::<WIDE>::default();
    let mut imag = Sum::<WIDE>::default();
    for value in values {
        if na_rm && (value.r.is_nan() || value.i.is_nan()) {
            continue;
        }
        real.add(value.r);
        imag.add(value.i);
    }
    // GNU's csum casts both components directly, without rsum's range check.
    RComplex {
        r: real.finish(false),
        i: imag.finish(false),
    }
}

fn real_subtotal<const WIDE: bool>(values: &[f64], na_rm: bool) -> f64 {
    let mut accumulator = Sum::<WIDE>::default();
    for &value in values {
        if !na_rm || !value.is_nan() {
            accumulator.add(value);
        }
    }
    let sum = accumulator.finish(true);
    // A missing value takes precedence over an ordinary NaN within the
    // same argument. Keep this independent of the host's payload selection.
    if !na_rm
        && sum.is_nan()
        && values
            .iter()
            .any(|v| v.is_nan() && v.to_bits() as u32 == NA_REAL_BITS as u32)
    {
        f64::from_bits(NA_REAL_BITS)
    } else {
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_policies_round_after_each_addition() {
        let large = 2_f64.powi(53);
        let input = [large, 1.0, -large];
        assert_eq!(real_subtotal::<false>(&input, false), 0.0);
        assert_eq!(real_subtotal::<true>(&input, false), 1.0);
        assert_eq!(sum_real(&input, false), if EXTENDED { 1.0 } else { 0.0 });

        // At 2^64 the spacing above is two, the spacing below is one.
        // These test ties, a sticky bit and subtraction across the boundary.
        let x = 2_f64.powi(64);
        for (addend, expected) in [
            (1.0, 0.0),
            (1.0_f64.next_up(), 2.0),
            (3.0, 4.0),
            (-0.5, 0.0),
            ((-0.5_f64).next_down(), -1.0),
        ] {
            assert_eq!(real_subtotal::<true>(&[x, addend, -x], false), expected);
        }
        // The subtotal is rounded to 64 bits before the binary64 cast.
        assert_eq!(
            real_subtotal::<true>(&[large, 1.0, 2_f64.powi(-12)], false),
            large
        );
    }

    #[test]
    fn subnormals_overflow_and_signed_zero() {
        let tiny = f64::from_bits(1);
        let min = f64::MIN_POSITIVE;
        assert_eq!(real_subtotal::<true>(&[min, -min.next_down()], false), tiny);
        assert_eq!(
            real_subtotal::<true>(&[-min, tiny], false),
            -min.next_down()
        );
        assert_eq!(
            real_subtotal::<true>(&[-0.0, -tiny, tiny], false).to_bits(),
            0
        );
        let max = f64::MAX;
        assert_eq!(real_subtotal::<true>(&[max, max, -max], false), max);
        assert_eq!(
            real_subtotal::<false>(&[max, max, -max], false),
            f64::INFINITY
        );
        let extra = 2_f64.powi(960);
        assert_eq!(
            real_subtotal::<true>(&[-max, -extra], false),
            f64::NEG_INFINITY
        );
        let values = [
            RComplex { r: max, i: -max },
            RComplex {
                r: extra,
                i: -extra,
            },
        ];
        let z = complex_subtotal::<true>(&values, false);
        assert_eq!((z.r, z.i), (max, -max));
    }

    #[test]
    fn missing_values_and_complex_components() {
        let missing = f64::from_bits(NA_REAL_BITS);
        let values = [f64::NAN, 2.0, missing];
        assert_eq!(
            real_subtotal::<true>(&values, false).to_bits(),
            NA_REAL_BITS
        );
        assert_eq!(real_subtotal::<true>(&values, true), 2.0);
        assert!(real_subtotal::<true>(&[f64::INFINITY, f64::NEG_INFINITY], true).is_nan());
        let x = 2_f64.powi(53);
        let z = [
            RComplex { r: x, i: -x },
            RComplex {
                r: 77.0,
                i: missing,
            },
            RComplex { r: 1.0, i: -1.0 },
            RComplex { r: -x, i: x },
        ];
        let wide = complex_subtotal::<true>(&z, true);
        let narrow = complex_subtotal::<false>(&z, true);
        assert_eq!((wide.r, wide.i), (1.0, -1.0));
        assert_eq!((narrow.r, narrow.i), (0.0, 0.0));
        let target = sum_complex(&z, true);
        let expected = if EXTENDED { wide } else { narrow };
        assert_eq!((target.r, target.i), (expected.r, expected.i));
    }
}
