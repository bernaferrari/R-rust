//! C99 complex operations used by R's binary arithmetic.
use r_core::object::RComplex as Z;

const ONE: Z = Z { r: 1.0, i: 0.0 };

fn infinite(z: Z) -> bool {
    z.r.is_infinite() || z.i.is_infinite()
}

// Normalize an infinite operand to a signed direction. Finite components
// (including signed zeros) do not contribute to this direction.
fn direction(z: Z) -> Z {
    let component = |x: f64| (if x.is_infinite() { 1.0_f64 } else { 0.0 }).copysign(x);
    Z {
        r: component(z.r),
        i: component(z.i),
    }
}

pub(in crate::primitives) fn multiply(x: Z, y: Z) -> Z {
    let product = |a: Z, b: Z| Z {
        r: a.r * b.r - a.i * b.i,
        i: a.r * b.i + a.i * b.r,
    };
    let z = product(x, y);
    if !(z.r.is_nan() && z.i.is_nan()) {
        return z;
    }
    let overflow = [x.r * y.r, x.r * y.i, x.i * y.r, x.i * y.i]
        .iter()
        .any(|p| p.is_infinite());
    if !infinite(x) && !infinite(y) && !overflow {
        return z;
    }
    let finite_part = |v: f64| if v.is_nan() { 0.0_f64.copysign(v) } else { v };
    let recovered = |v: Z| {
        if infinite(v) {
            direction(v)
        } else {
            Z {
                r: finite_part(v.r),
                i: finite_part(v.i),
            }
        }
    };
    let u = product(recovered(x), recovered(y));
    Z {
        r: f64::INFINITY * u.r,
        i: f64::INFINITY * u.i,
    }
}

pub(super) fn divide(x: Z, y: Z) -> Z {
    if y.r == 0.0 && y.i == 0.0 {
        let infinity = f64::INFINITY.copysign(y.r);
        return Z {
            r: infinity * x.r,
            i: infinity * x.i,
        };
    }
    if infinite(y) && x.r.is_finite() && x.i.is_finite() {
        let unit = direction(y);
        return Z {
            r: 0.0 * (x.r * unit.r + x.i * unit.i),
            i: 0.0 * (x.i * unit.r - x.r * unit.i),
        };
    }
    if infinite(x) && y.r.is_finite() && y.i.is_finite() {
        let unit = direction(x);
        return Z {
            r: f64::INFINITY * (unit.r * y.r + unit.i * y.i),
            i: f64::INFINITY * (unit.i * y.r - unit.r * y.i),
        };
    }
    // Smith's ratio keeps the smaller denominator component bounded.
    // Scale the operands together near the exponent limits, so that even
    // MAX + MAX or subnormal / subnormal can yield an ordinary quotient.
    let largest = x.r.abs().max(x.i.abs()).max(y.r.abs()).max(y.i.abs());
    // Do not halve a subnormal denominator when the numerator is huge.
    // In that case an overflowing numerator sum already implies an
    // infinite quotient, and cancellation still gives an exact zero.
    let scale = if largest >= f64::MAX / 2.0 && y.r.abs().max(y.i.abs()) >= 1.0 {
        0.5
    } else if largest < f64::MIN_POSITIVE / f64::EPSILON {
        1.0 / f64::EPSILON
    } else {
        1.0
    };
    let (a, b, c, d) = (x.r * scale, x.i * scale, y.r * scale, y.i * scale);
    if d.abs() <= c.abs() {
        let ratio = d / c;
        let den = c + d * ratio;
        Z {
            r: (a + b * ratio) / den,
            i: (b - a * ratio) / den,
        }
    } else {
        let ratio = c / d;
        let den = d + c * ratio;
        Z {
            r: (a * ratio + b) / den,
            i: (b * ratio - a) / den,
        }
    }
}

pub(super) fn log_abs(z: Z) -> f64 {
    let modulus = z.r.hypot(z.i);
    // The logarithm can be finite when the modulus exceeds f64::MAX.
    if modulus.is_infinite() && !infinite(z) {
        return (0.5 * z.r).hypot(0.5 * z.i).ln() + std::f64::consts::LN_2;
    }
    if modulus.is_subnormal() {
        return (z.r / f64::EPSILON).hypot(z.i / f64::EPSILON).ln() + f64::EPSILON.ln();
    }
    modulus.ln()
}

pub(super) fn power(x: Z, y: Z) -> Z {
    if x.r == 0.0 && x.i == 0.0 {
        return if y.i == 0.0 {
            Z {
                r: super::r_pow_gnu(0.0, y.r),
                i: 0.0,
            }
        } else {
            Z {
                r: f64::NAN,
                i: f64::NAN,
            }
        };
    }
    // GNU complex.c handles small integral powers without polar rounding.
    if y.i == 0.0 && y.r.fract() == 0.0 && y.r.abs() <= 65536.0 {
        let mut exponent = y.r.abs() as u32;
        if exponent == 1 {
            return if y.r < 0.0 { divide(ONE, x) } else { x };
        }
        let mut base = x;
        let mut z = ONE;
        while exponent > 0 {
            if exponent & 1 != 0 {
                z = multiply(z, base);
            }
            exponent >>= 1;
            if exponent != 0 {
                base = multiply(base, base);
            }
        }
        return if y.r < 0.0 { divide(ONE, z) } else { z };
    }
    let theta = x.i.atan2(x.r);
    let lr = log_abs(x);
    let magnitude = (y.r * lr - y.i * theta).exp();
    // A real exponent has no logarithmic phase term, even at infinity.
    let phase = if y.i == 0.0 {
        y.r * theta
    } else {
        y.r * theta + y.i * lr
    };
    Z {
        r: magnitude * phase.cos(),
        i: magnitude * phase.sin(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_extremes_keep_the_direction_of_the_quotient() {
        let huge = Z {
            r: f64::MAX,
            i: f64::MAX,
        };
        let tiny = Z {
            r: f64::from_bits(1),
            i: f64::from_bits(1),
        };
        for value in [huge, tiny] {
            let z = divide(value, value);
            assert_eq!((z.r, z.i), (1.0, 0.0));
        }
        let z = divide(huge, tiny);
        assert_eq!((z.r, z.i), (f64::INFINITY, 0.0));
        let z = divide(tiny, huge);
        assert_eq!((z.r, z.i), (0.0, 0.0));
    }
}
