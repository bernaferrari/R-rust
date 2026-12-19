#![forbid(unsafe_code)]
//! Bounded GNU R number grammar and arithmetic, independent of runtime state.
//!
//! Operation order follows pinned util.c/R_strtod5. This is deliberately not
//! C99 strtod: GNU accepts repeated hexadecimal points and has distinct
//! intermediate-underflow behavior. No full cross-platform precision claim is
//! implied by matching this target's independently captured numerical controls.
// R_strtod5 returns a quiet NA for rejected tokens on both pinned builds.
// Public character coercion separately constructs a signalling NA when
// the entire string cannot be converted.
const NA_INTEGER: i32 = i32::MIN;
const NA_REAL: f64 = f64::from_bits(0x7ff8_0000_0000_07a2);

#[derive(Clone, Copy, Debug)]
pub struct ParsedNumber {
    pub value: f64,
    /// Offset into the supplied bytes, including leading C whitespace.
    pub consumed: usize,
    /// GNU numerals="warn.loss" requests one accuracy warning before return.
    pub accuracy_loss: bool,
}
impl ParsedNumber {
    fn rejected(accuracy_loss: bool) -> Self {
        Self {
            value: NA_REAL,
            consumed: 0,
            accuracy_loss,
        }
    }
}
fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12)
}
fn starts_case_insensitive(input: &[u8], offset: usize, word: &[u8]) -> bool {
    input[offset..]
        .get(..word.len())
        .is_some_and(|bytes| bytes.eq_ignore_ascii_case(word))
}
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
/// Saturate only bookkeeping beyond finite-input numerical relevance. The
/// original exponent prefix rule bounds even adversarial exponent spellings.
fn exponent(input: &[u8], cursor: &mut usize) -> Option<i64> {
    let negative = input.get(*cursor) == Some(&b'-');
    if matches!(input.get(*cursor), Some(b'-' | b'+')) {
        *cursor += 1;
    }
    let first_digit = *cursor;
    let mut value = 0_i64;
    while let Some(byte @ b'0'..=b'9') = input.get(*cursor) {
        if value < 9999 {
            value = value * 10 + i64::from(*byte - b'0');
        }
        *cursor += 1;
    }
    (*cursor != first_digit).then_some(if negative { -value } else { value })
}
fn loss(mantissa: f64, exact: i32) -> Result<bool, ParsedNumber> {
    if exact != 0 && mantissa > 9_007_199_254_740_991.0 {
        if exact == NA_INTEGER {
            Ok(true)
        } else {
            Err(ParsedNumber::rejected(false))
        }
    } else {
        Ok(false)
    }
}
// Keep one grammar for both LDOUBLE formats. Only the intermediate
// arithmetic differs, including the compiler's contraction on arm64.
use super::extended::{Extended, USE_EXTENDED};

trait Mantissa: Copy {
    // The direct ABI preserves the signalling payload of an explicit NA
    // on Linux x86-64. The arm64 build quiets it before returning.
    const EXPLICIT_NA: f64;
    fn new(value: f64) -> Self;
    fn digit(self, base: f64, digit: u8) -> Self;
    fn times(self, value: Self) -> Self;
    fn over(self, value: Self) -> Self;
    fn finish(self, check_range: bool) -> f64;
}

/// Exact single-rounding IEEE-754 binary64 `a * base + digit` for the parser's
/// non-negative accumulator (`base` is `10.0` or `16.0`, `digit` in `0..=15`).
/// Implemented in pure integer arithmetic so strict portable builds and Miri
/// never invoke `libm::fma`'s x86 CPUID dispatch.
fn fused_mul_add_digit(a: f64, base: f64, digit: u8) -> f64 {
    debug_assert!(base == 10.0 || base == 16.0);
    let d = u128::from(digit);
    if !a.is_finite() {
        return a * base + f64::from(digit);
    }
    if a == 0.0 {
        return f64::from(digit);
    }
    let bits = a.to_bits();
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let a_exp = exp_bits - 1023;
    if a_exp < 0 {
        // Parser accumulators are always 0.0 or >= 1.0; handle < 1.0 defensively.
        return a * base + f64::from(digit);
    }
    let mant = (1_u64 << 52) | (bits & ((1_u64 << 52) - 1));
    let p = u128::from(mant) * u128::from(base as u64);
    let e = a_exp - 52;
    let (s, exp2): (u128, i32) = if e >= 0 {
        if e <= 70 {
            ((p << (e as u32)) + d, 0)
        } else if d == 0 {
            (p, e)
        } else {
            // `digit` is strictly smaller than 1/2 ULP of `p * 2^e`; keep it as a sticky bit.
            ((p << 1) | 1, e - 1)
        }
    } else {
        let shift = (-e) as u32;
        (p + (d << shift), e)
    };
    round_u128_to_f64(s, exp2)
}

/// Round a strictly positive integer `s * 2^exp2` to binary64 using
/// round-to-nearest, ties-to-even.
fn round_u128_to_f64(s: u128, exp2: i32) -> f64 {
    let bits_len = 128 - s.leading_zeros();
    let mut unbiased = exp2 + (bits_len as i32) - 1;
    if unbiased > 1023 {
        return f64::INFINITY;
    }
    let sig = if bits_len <= 53 {
        s << (53 - bits_len)
    } else {
        let drop = bits_len - 53;
        let q = s >> drop;
        let rem = s & ((1_u128 << drop) - 1);
        let half = 1_u128 << (drop - 1);
        let rounded = if rem > half || (rem == half && (q & 1) == 1) {
            q + 1
        } else {
            q
        };
        if rounded == (1_u128 << 53) {
            unbiased += 1;
            if unbiased > 1023 {
                return f64::INFINITY;
            }
            rounded >> 1
        } else {
            rounded
        }
    };
    let biased = (unbiased + 1023) as u64;
    let frac = (sig as u64) & ((1_u64 << 52) - 1);
    f64::from_bits((biased << 52) | frac)
}

impl Mantissa for f64 {
    const EXPLICIT_NA: f64 = NA_REAL;
    fn new(value: f64) -> Self {
        value
    }
    fn digit(self, base: f64, digit: u8) -> Self {
        fused_mul_add_digit(self, base, digit)
    }
    fn times(self, value: Self) -> Self {
        self * value
    }
    fn over(self, value: Self) -> Self {
        self / value
    }
    fn finish(self, _: bool) -> f64 {
        self
    }
}

impl Mantissa for Extended {
    const EXPLICIT_NA: f64 = f64::from_bits(crate::object::NA_REAL_BITS);
    fn new(value: f64) -> Self {
        Self::from_unsigned(value)
    }
    fn digit(self, base: f64, digit: u8) -> Self {
        let mut value = self.product(Self::new(base));
        value.add_finite(f64::from(digit));
        value
    }
    fn times(self, value: Self) -> Self {
        self.product(value)
    }
    fn over(self, value: Self) -> Self {
        self.quotient(value)
    }
    fn finish(self, check_range: bool) -> f64 {
        self.to_f64(check_range)
    }
}

fn power_factor<T: Mantissa>(mut exponent: u64, base: f64, reciprocal: bool) -> T {
    // In R_strtod5, p2 is double even when fac and p10 are LDOUBLE.
    if base == 2.0 && exponent >= 1024 {
        return T::new(f64::INFINITY);
    }
    let mut factor = T::new(1.0);
    let mut power = T::new(base);
    while exponent != 0 {
        if exponent & 1 != 0 {
            factor = if reciprocal {
                factor.over(power)
            } else {
                factor.times(power)
            };
        }
        exponent >>= 1;
        power = power.times(power);
    }
    factor
}

/// Parse one GNU numeric prefix. Embedded NUL ends the bounded token exactly as
/// the native adapter's C string does. A failed token consumes zero bytes.
/// `exact=0` permits loss; `NA_INTEGER` warns; other nonzero values reject it.
/// No warning, allocation of R objects, native FFI or callback occurs here.
pub fn parse_number(input: &[u8], decimal: u8, allow_na: bool, exact: i32) -> ParsedNumber {
    if USE_EXTENDED {
        parse_with::<Extended>(input, decimal, allow_na, exact)
    } else {
        parse_with::<f64>(input, decimal, allow_na, exact)
    }
}

fn parse_with<T: Mantissa>(input: &[u8], decimal: u8, allow_na: bool, exact: i32) -> ParsedNumber {
    let input = input.split(|byte| *byte == 0).next().unwrap_or_default();
    let mut cursor = 0;
    while input.get(cursor).is_some_and(|byte| whitespace(*byte)) {
        cursor += 1;
    }
    if allow_na && input[cursor..].starts_with(b"NA") {
        return ParsedNumber {
            value: T::EXPLICIT_NA,
            consumed: cursor + 2,
            accuracy_loss: false,
        };
    }
    let negative = input.get(cursor) == Some(&b'-');
    if matches!(input.get(cursor), Some(b'-' | b'+')) {
        cursor += 1;
    }
    let sign = if negative { -1.0 } else { 1.0 };
    for (word, value) in [
        (b"NaN".as_slice(), f64::NAN),
        (b"infinity".as_slice(), f64::INFINITY),
        (b"Inf".as_slice(), f64::INFINITY),
    ] {
        if starts_case_insensitive(input, cursor, word) {
            return ParsedNumber {
                // The NaN token is unsigned, even with a leading minus.
                value: if value.is_nan() {
                    f64::NAN
                } else {
                    sign * value
                },
                consumed: cursor + word.len(),
                accuracy_loss: false,
            };
        }
    }
    let mut mantissa = T::new(0.0);
    if input.len() - cursor > 2
        && input.get(cursor) == Some(&b'0')
        && matches!(input.get(cursor + 1), Some(b'x' | b'X'))
    {
        cursor += 2;
        let mut fractional_bits = None::<i64>;
        while let Some(byte) = input.get(cursor) {
            if let Some(digit) = hex_digit(*byte) {
                mantissa = mantissa.digit(16.0, digit);
                if let Some(bits) = &mut fractional_bits {
                    *bits = bits.saturating_add(4);
                }
            } else if *byte == decimal {
                // This reset, and acceptance without digits, are actual GNU
                // grammar: 0x. -> 0 and 0x1.2.3 -> 18.1875.
                fractional_bits = Some(0);
            } else {
                break;
            }
            cursor += 1;
        }
        let accuracy_loss = match loss(mantissa.finish(false), exact) {
            Ok(loss) => loss,
            Err(rejected) => return rejected,
        };
        let mut power = 0_i64;
        if matches!(input.get(cursor), Some(b'p' | b'P')) {
            cursor += 1;
            let Some(parsed) = exponent(input, &mut cursor) else {
                return ParsedNumber::rejected(accuracy_loss);
            };
            power = parsed;
        }
        if mantissa.finish(false) != 0.0 {
            if let Some(bits) = fractional_bits.filter(|bits| *bits > 0) {
                if power.saturating_sub(bits) < -122 {
                    mantissa = mantissa.over(power_factor(bits as u64, 2.0, false));
                } else {
                    power -= bits;
                }
            }
            if power < 0 {
                mantissa = mantissa.over(power_factor(power.unsigned_abs(), 2.0, false));
            } else {
                mantissa = mantissa.times(power_factor(power as u64, 2.0, false));
            }
        }
        return ParsedNumber {
            value: sign * mantissa.finish(false),
            consumed: cursor,
            accuracy_loss,
        };
    }
    let mut digits = 0_i64;
    let mut power = 0_i64;
    while let Some(byte @ b'0'..=b'9') = input.get(cursor) {
        mantissa = mantissa.digit(10.0, *byte - b'0');
        digits = digits.saturating_add(1);
        cursor += 1;
    }
    if input.get(cursor) == Some(&decimal) {
        cursor += 1;
        while let Some(byte @ b'0'..=b'9') = input.get(cursor) {
            mantissa = mantissa.digit(10.0, *byte - b'0');
            digits = digits.saturating_add(1);
            power = power.saturating_sub(1);
            cursor += 1;
        }
    }
    if digits == 0 {
        return ParsedNumber::rejected(false);
    }
    let accuracy_loss = match loss(mantissa.finish(false), exact) {
        Ok(loss) => loss,
        Err(rejected) => return rejected,
    };
    if matches!(input.get(cursor), Some(b'e' | b'E')) {
        cursor += 1;
        let Some(parsed) = exponent(input, &mut cursor) else {
            return ParsedNumber::rejected(accuracy_loss);
        };
        power = power.saturating_add(parsed);
    }
    // Preserve GNU's compensation before subnormal scaling, including its
    // sequence of divisions, rather than replacing it with powi/libm.
    if power.saturating_add(digits) < -300 {
        for _ in 0..digits {
            mantissa = mantissa.over(T::new(10.0));
        }
        power = power.saturating_add(digits);
    }
    if power < -307 {
        mantissa = mantissa.times(power_factor(power.unsigned_abs(), 10.0, true));
    } else if power < 0 {
        mantissa = mantissa.over(power_factor(power.unsigned_abs(), 10.0, false));
    } else if mantissa.finish(false) != 0.0 {
        mantissa = mantissa.times(power_factor(power as u64, 10.0, false));
    }
    ParsedNumber {
        value: sign * mantissa.finish(true),
        consumed: cursor,
        accuracy_loss,
    }
}

/// Parse a complete GNU numeric string — the trimmed input must consume
/// exactly, or the parse fails. Canonical home for the pure world's lexer.
pub fn parse_double_str(s: &str) -> Option<f64> {
    let trimmed =
        s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r'));
    if trimmed.is_empty() || trimmed.as_bytes().contains(&0) {
        return None;
    }
    let parsed = parse_number(trimmed.as_bytes(), b'.', false, 0);
    (parsed.consumed == trimmed.len()).then_some(parsed.value)
}

/// NA bit-pattern check for the numeric parser's tests — NaN with GNU's
/// payload exactly as value::object::NA_REAL_BITS encodes.
#[cfg(test)]
fn is_na_bits(x: f64) -> bool {
    x.is_nan() && (x.to_bits() as u32) == 0x07A2
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bytes(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }
    #[test]
    fn binary64_digit_accumulation_is_portable_even_on_extended_hosts() {
        // Exercise the binary64 path directly under isolated Miri on x86 as well.
        let parsed = parse_with::<f64>(b"9007199254740993", b'.', false, 0);
        assert_eq!(parsed.consumed, 16);
        assert_eq!(parsed.value, 9007199254740992.0);

        // The final product is exactly halfway between two binary64
        // values. Rounding before adding the last digit gives …008,
        // while GNU R's fused digit step gives …012.
        let fused = parse_with::<f64>(b"20000000000000011", b'.', false, 0);
        assert_eq!(fused.consumed, 17);
        assert_eq!(fused.value.to_bits(), 0x4351_c379_37e0_8003);

        // Exact ties-to-even, large exponent sticky-bit, and overflow boundaries.
        assert_eq!(fused_mul_add_digit(0.0, 10.0, 7), 7.0);
        assert_eq!(
            fused_mul_add_digit(2_000_000_000_000_001.0, 10.0, 1).to_bits(),
            0x4351_c379_37e0_8003
        );
        assert_eq!(fused_mul_add_digit(f64::MAX, 10.0, 0), f64::INFINITY);
        assert_eq!(
            fused_mul_add_digit(f64::from_bits(0x47c0_0000_0000_0000), 16.0, 15).to_bits(),
            0x4800_0000_0000_0000
        );
        assert_eq!(
            fused_mul_add_digit(f64::from_bits(0x7fd0_0000_0000_0000), 10.0, 9),
            f64::INFINITY
        );
        // Exact largest finite input that rounds to f64::MAX under * 10 + 9,
        // and the next ULP which overflows to infinity.
        assert_eq!(
            fused_mul_add_digit(f64::from_bits(0x7fb9_9999_9999_9999), 10.0, 9),
            f64::MAX
        );
        assert_eq!(
            fused_mul_add_digit(f64::from_bits(0x7fb9_9999_9999_999a), 10.0, 9),
            f64::INFINITY
        );
        // Exact tie-to-even check at 2^53 boundary: 2^52 * 10 = 5 * 2^53 (odd ULP + 1 -> even).
        assert_eq!(
            fused_mul_add_digit((1_u64 << 52) as f64, 10.0, 1).to_bits(),
            (((1_u64 << 52) * 10) as f64).to_bits()
        );
    }

    #[test]
    fn gnu_number_prefix_preserves_abi_nan_payloads() {
        // Direct R_strtod5 controls from scripts/number_oracle.R, r90451.
        const QUIET: u64 = 0x7ff8_0000_0000_07a2;
        const SIGNAL: u64 = 0x7ff0_0000_0000_07a2;
        for exact in [0, 1, NA_INTEGER] {
            for allow in [false, true] {
                for text in ["", " ", ".", "+.", "-.", "+1e+", "-1e+", "+NA", "-NA"] {
                    let parsed = parse_number(text.as_bytes(), b'.', allow, exact);
                    assert_eq!(parsed.consumed, 0);
                    assert_eq!(parsed.value.to_bits(), QUIET);
                    assert!(!parsed.accuracy_loss);
                }
                for text in [" NaN", "-NaN"] {
                    let parsed = parse_number(text.as_bytes(), b'.', allow, exact);
                    assert_eq!(parsed.value.to_bits(), 0x7ff8_0000_0000_0000);
                    assert_eq!(parsed.consumed, text.len());
                    assert!(!parsed.accuracy_loss);
                }
                for text in [
                    "9007199254740993",
                    "+9007199254740993",
                    "-9007199254740993",
                    "0x20000000000001",
                    "-0x20000000000001",
                ] {
                    let parsed = parse_number(text.as_bytes(), b'.', allow, exact);
                    let rounded = if text.starts_with('-') {
                        -9_007_199_254_740_992_f64
                    } else {
                        9_007_199_254_740_992_f64
                    };
                    assert_eq!(
                        parsed.value.to_bits(),
                        if exact == 1 { QUIET } else { rounded.to_bits() }
                    );
                    assert_eq!(parsed.consumed, if exact == 1 { 0 } else { text.len() });
                    assert_eq!(parsed.accuracy_loss, exact == NA_INTEGER);
                }
                for (parsed, bits) in [
                    (parse_with::<f64>(b"NA", b'.', allow, exact), QUIET),
                    (
                        parse_with::<Extended>(b"NA", b'.', allow, exact),
                        if allow { SIGNAL } else { QUIET },
                    ),
                    (
                        parse_number(b"NA", b'.', allow, exact),
                        if allow && USE_EXTENDED { SIGNAL } else { QUIET },
                    ),
                ] {
                    assert_eq!(parsed.consumed, if allow { 2 } else { 0 });
                    assert_eq!(parsed.value.to_bits(), bits);
                    assert!(!parsed.accuracy_loss);
                }
            }
        }
    }

    #[test]
    fn bounded_gnu_parser_matches_independent_double_coercion_table() {
        for row in include_str!("fixtures/number-coercion.tsv").lines() {
            let columns = row.split('|').collect::<Vec<_>>();
            if columns[1] != "double" {
                continue;
            }
            let input = bytes(columns[0]);
            check_coercion::<f64>(&input, &bytes(columns[2]));
            // The table records the binary64 build. These are the only
            // different rows when R_strtod5 runs with 64-bit significands.
            let extended = match input.as_slice() {
                b"0.99999999999999978" | b"0.99999999999999977" | b"0.99999999999999979" => {
                    0x3fef_ffff_ffff_fffe_u64.to_le_bytes()
                }
                b"1e-308" => 0x0007_30d6_7819_e8d2_u64.to_le_bytes(),
                _ => bytes(columns[2]).try_into().unwrap(),
            };
            check_coercion::<Extended>(&input, &extended);
        }
    }
    fn check_coercion<T: Mantissa>(input: &[u8], bits: &[u8]) {
        let parsed = parse_with::<T>(input, b'.', false, 0);
        assert!(parsed.consumed <= input.len());
        let actual = if input[parsed.consumed..]
            .iter()
            .all(|byte| whitespace(*byte))
        {
            parsed.value
        } else {
            NA_REAL
        };
        let expected = f64::from_le_bytes(bits.try_into().unwrap());
        if expected.is_nan() {
            assert!(actual.is_nan(), "{:?}", String::from_utf8_lossy(input));
            assert_eq!(is_na_bits(actual), is_na_bits(expected));
        } else {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "{:?}",
                String::from_utf8_lossy(input)
            );
        }
    }
    #[test]
    fn bounded_gnu_parser_preserves_original_near_two_underflow_and_exact_modes() {
        // Pinned util.c/R_strtod5, compiled with binary64 and independently
        // evaluated with MPFR at x87 precision, rounding after each operation.
        for (input, ordinary, wide) in [
            (
                "1.9999999999999998",
                2.0_f64.to_bits(),
                0x3fff_ffff_ffff_ffff,
            ),
            ("1e-308", 0x0007_30d6_7819_e8d1, 0x0007_30d6_7819_e8d2),
            ("0x1p-1074", 0, 0),
            ("0x1.2.3", 18.1875_f64.to_bits(), 18.1875_f64.to_bits()),
            ("0x.", 0, 0),
            (
                "0.045350212095058476",
                0x3fa7_3824_9ba1_3fcb,
                0x3fa7_3824_9ba1_3fca,
            ),
            (
                "4.64906012307645596e-240",
                0x0e3e_ffff_ffff_fffc,
                0x0e3f_0000_0000_0000,
            ),
            (
                "2.850864888117265e-306",
                0x0080_03fb_f3e4_1615,
                0x0080_03fb_f3e4_1618,
            ),
            ("1.20e308", 0x7fe5_5c57_6d81_572a, 0x7fe5_5c57_6d81_5726),
        ] {
            let input = input.as_bytes();
            for (result, bits) in [
                (parse_with::<f64>(input, b'.', false, 0), ordinary),
                (parse_with::<Extended>(input, b'.', false, 0), wide),
                (
                    parse_number(input, b'.', false, 0),
                    if USE_EXTENDED { wide } else { ordinary },
                ),
            ] {
                assert_eq!(result.value.to_bits(), bits);
                assert_eq!(result.consumed, input.len());
            }
        }
        for input in [
            b"9007199254740993".as_slice(),
            b"0x20000000000001",
            b"1.9999999999999998",
        ] {
            let result = parse_number(input, b'.', false, 1);
            assert!(is_na_bits(result.value));
            assert_eq!(result.consumed, 0);
            assert!(!result.accuracy_loss);
            let result = parse_number(input, b'.', false, NA_INTEGER);
            assert_eq!(result.consumed, input.len());
            assert!(result.accuracy_loss);
        }
        let malformed = parse_number(b"9007199254740993e+", b'.', false, NA_INTEGER);
        assert_eq!(malformed.consumed, 0);
        assert!(malformed.accuracy_loss);
    }
    #[test]
    fn bounded_gnu_parser_limits_offsets_for_all_byte_prefixes_and_decimal_delimiters() {
        let bytes = (0..=255).collect::<Vec<u8>>();
        for offset in 0..bytes.len() {
            for length in 0..=bytes.len() - offset {
                let input = &bytes[offset..offset + length];
                let result = parse_number(input, b'.', false, 0);
                assert!(result.consumed <= input.len());
            }
        }
        for delimiter in 0..=255 {
            assert!(parse_number(b"  +1,25e2trailer", delimiter, false, 0).consumed <= 16);
        }
        let comma = parse_number(b" \t-1,25e2x", b',', false, 0);
        assert_eq!(comma.value, -125.0);
        assert_eq!(comma.consumed, 9);
        let na = parse_number(b" \tNArest", b'.', true, 0);
        assert!(is_na_bits(na.value));
        assert_eq!(na.consumed, 4);
        assert_eq!(parse_number(b"+NA", b'.', true, 0).consumed, 0);
        assert_eq!(parse_number(b"1\0suffix", b'.', false, 0).consumed, 1);
    }
}
