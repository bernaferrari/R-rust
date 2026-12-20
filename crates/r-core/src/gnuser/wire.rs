//! Low-level wire token formatting, parsing, escaping, and primitive output
//! buffering shared across the GNU serialization encoder and decoder.

use super::{
    ALTREP_SXP, BCODESXP, CLOSXP, CPLXSXP, ENVSXP, EXPRSXP, EXTPTRSXP, INTSXP, LANGSXP, LGLSXP,
    LISTSXP, PROMSXP, RAWSXP, REALSXP, S4SXP, STRSXP, SYMSXP, VECSXP, WEAKREFSXP,
};
use super::{
    ASCII_MASK, BUILTINSXP, BYTES_MASK, HAS_ATTR_BIT, HAS_TAG_BIT, IS_OBJECT_BIT, LATIN1_MASK,
    MIN_READER_V2, MIN_READER_V3, SPECIALSXP, UTF8_MASK, WRITER_VERSION, WireFormat,
};
use crate::intern::EncMark;
use crate::locale::NativeEncoding;
use crate::object::{NA_REAL_BITS, RObject};
use crate::primitive_ids::PrimitiveId;

// ---------------------------------------------------------------------------
// Real number formatting — exact `%.16g` and `%a` emulation
// ---------------------------------------------------------------------------

/// C printf's `%.16g` exactly as glibc arranges: 16 significant digits,
/// `%e` style when the decimal exponent of the rounded rendering falls
/// outside [-4, 16), trailing zeros stripped, exponent signed and padded
/// to at least two digits. Rust's fixed-precision formatting rounds
/// correctly from the exact binary expansion exactly as glibc's does,
/// so the digits agree bitwise.
pub fn format_g16(d: f64) -> String {
    // The exponent of the e-style rendering selects %f vs %e style.
    // The probe already carries the rounded digits, so a carry into the
    // next decade selects the same branch as %g.
    let probe = format!("{:.15e}", d);
    let Some((mantissa_part, exp_part)) = probe.rsplit_once('e') else {
        return probe;
    };
    let exp: i32 = exp_part.parse().unwrap_or(0);
    if (-4..16).contains(&exp) {
        // f style with precision P - 1 - X, trailing zeros stripped.
        let precision = (15 - exp) as usize;
        let body = format!("{d:.precision$}");
        strip_decimal_zeros(body)
    } else {
        // e style with precision P - 1, trailing zeros stripped in the
        // mantissa, exponent reformatted to C's signed padded form.
        let mantissa = strip_decimal_zeros(mantissa_part.to_string());
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", exp.abs())
    }
}

/// Strip trailing fractional zeros exactly as %g's rendering arranges —
/// an all-zero fraction strips the decimal point too.
fn strip_decimal_zeros(body: String) -> String {
    if !body.contains('.') {
        return body;
    }
    let trimmed = body.trim_end_matches('0');
    trimmed.trim_end_matches('.').to_string()
}

/// C printf's `%a` rendering: the `0x1` leading digit
/// with up to thirteen hex mantissa digits — trailing zero nibbles
/// stripped, the point stripped when no fraction digits remain — then
/// the binary exponent in signed decimal. Darwin normalizes subnormals;
/// glibc keeps the leading zero and fixed exponent -1022.
pub fn format_hex_float(d: f64) -> String {
    let bits = d.to_bits();
    let sign = if bits >> 63 != 0 { "-" } else { "" };
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & 0xf_ffff_ffff_ffff;
    if exp_bits == 0 && frac == 0 {
        return format!("{sign}0x0p+0");
    }
    if exp_bits == 0 && cfg!(all(target_os = "linux", target_env = "gnu")) {
        let hex = format!("{frac:013x}");
        return format!("{sign}0x0.{}p-1022", hex.trim_end_matches('0'));
    }
    // Normalize: the leading 1 bit and everything below it. For normals
    // the implicit leading bit carries exponent exp_bits - 1023; for
    // subnormals the fraction's own leading set bit plays that role.
    let (mantissa, exponent) = if exp_bits != 0 {
        ((1u64 << 52) | frac, exp_bits - 1023)
    } else {
        let lead = 63 - frac.leading_zeros() as i32;
        (frac, lead - 1074)
    };
    // The hex fraction digits are the mantissa bits below the leading
    // one, most-significant first, grouped in nibbles with the final
    // partial nibble left-aligned — trailing zero nibbles then strip.
    let top_bit = 63 - mantissa.leading_zeros() as i32;
    let mut digits: Vec<u32> = Vec::new();
    let mut bit = top_bit - 1;
    while bit >= 0 {
        let mut nibble = 0u32;
        for _ in 0..4 {
            nibble <<= 1;
            if bit >= 0 {
                nibble |= ((mantissa >> bit) & 1) as u32;
                bit -= 1;
            }
        }
        digits.push(nibble);
    }
    while digits.last() == Some(&0) {
        digits.pop();
    }
    if digits.is_empty() {
        format!("{sign}0x1p{exponent:+}")
    } else {
        let mut hexits = String::new();
        for nibble in &digits {
            if let Some(ch) = char::from_digit(*nibble, 16) {
                hexits.push(ch);
            }
        }
        format!("{sign}0x1.{hexits}p{exponent:+}")
    }
}

/// Parse a hexadecimal float token exactly as C99 strtod arranges: hex
/// mantissa with optional point, binary exponent after `p`. Thirteen
/// fraction digits never overflow the exact u64 reconstruction, so the
/// power-of-two scaling rounds at most once at the subnormal boundary —
/// exactly as the hardware path arranges.
fn parse_hex_float(text: &str) -> Option<f64> {
    let (negative, body) = if let Some(stripped) = text.strip_prefix('-') {
        (true, stripped)
    } else {
        (false, text)
    };
    let body = body
        .strip_prefix("0x")
        .or_else(|| body.strip_prefix("0X"))?;
    let (mantissa_part, exp_part) = match body.find(['p', 'P']) {
        Some(idx) => (&body[..idx], &body[idx + 1..]),
        None => (body, "0"),
    };
    let exponent: i32 = exp_part.parse().ok()?;
    let (int_part, frac_part) = match mantissa_part.find('.') {
        Some(idx) => (&mantissa_part[..idx], &mantissa_part[idx + 1..]),
        None => (mantissa_part, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    let mut mantissa: u64 = 0;
    let mut digits_seen = 0u32;
    for ch in int_part.chars().chain(frac_part.chars()) {
        let digit = ch.to_digit(16)? as u64;
        // Past thirteen fraction digits the value cannot change within
        // the double's precision — additional digits round away exactly
        // as strtod's truncation arranges for inexact input.
        if digits_seen < 16 {
            mantissa = mantissa.checked_mul(16)?.checked_add(digit)?;
            digits_seen += 1;
        }
    }
    let shift = exponent.saturating_sub(4 * (frac_part.len() as i32));
    let mut value = mantissa as f64;
    // Scale by the power of two in bounded steps — powi overflows for
    // extreme exponents where the result correctly pins to inf or zero.
    if shift > 0 {
        value *= 2f64.powi(shift.min(2047));
    } else if shift < 0 {
        // Split at the normal exponent boundary so the divisor cannot
        // overflow to infinity before a representable subnormal is reached.
        let power = shift.unsigned_abs().min(2047);
        value /= 2f64.powi(power.min(1023) as i32);
        value /= 2f64.powi(power.saturating_sub(1023) as i32);
    }
    if negative {
        value = -value;
    }
    Some(value)
}

/// Parse one ASCII real token exactly as GNU's InReal arranges: the NA
/// and infinity vocabulary first, then C's `%lg` — decimal or hex float.
pub fn parse_real_token(word: &str) -> Option<f64> {
    match word {
        "NA" => return Some(f64::from_bits(NA_REAL_BITS)),
        "NaN" => return Some(f64::NAN),
        "Inf" => return Some(f64::INFINITY),
        "-Inf" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let hex = word.strip_prefix("0x").is_some()
        || word.strip_prefix("0X").is_some()
        || word
            .strip_prefix('-')
            .map(|s| s.starts_with("0x") || s.starts_with("0X"))
            .unwrap_or(false);
    if hex {
        return parse_hex_float(word);
    }
    word.parse::<f64>().ok()
}

// ---------------------------------------------------------------------------
// String escape processing exactly as GNU's OutString/InString arrange
// ---------------------------------------------------------------------------

/// ASCII string content escaping exactly as GNU's OutString: the control
/// vocabulary first, then bytes outside 33..=126 as three-digit octal —
/// GNU's signed-char check sends every high-bit byte through octal —
/// everything else verbatim.
fn escape_ascii_string(bytes: &[u8], out: &mut Vec<u8>) {
    for &b in bytes {
        match b {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x0b => out.extend_from_slice(b"\\v"),
            0x08 => out.extend_from_slice(b"\\b"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0x0c => out.extend_from_slice(b"\\f"),
            0x07 => out.extend_from_slice(b"\\a"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'?' => out.extend_from_slice(b"\\?"),
            b'\'' => out.extend_from_slice(b"\\'"),
            b'"' => out.extend_from_slice(b"\\\""),
            _ if b <= 32 || b > 126 => {
                out.push(b'\\');
                out.push(b'0' + (b >> 6));
                out.push(b'0' + ((b >> 3) & 7));
                out.push(b'0' + (b & 7));
            }
            _ => out.push(b),
        }
    }
}

// ---------------------------------------------------------------------------
// Wire type/flag helpers
// ---------------------------------------------------------------------------

pub(super) fn gnu_primitive_type(id: PrimitiveId) -> u32 {
    if id.is_special() || id == PrimitiveId::LAZY_PACKAGE_VARIABLE {
        SPECIALSXP
    } else {
        BUILTINSXP
    }
}

pub(super) fn gnu_typeof_value(body: Option<&RObject>) -> u32 {
    match body {
        None | Some(RObject::Nil) => 0,
        Some(RObject::Symbol { .. }) => SYMSXP,
        Some(RObject::Pairlist { .. }) => LISTSXP,
        Some(RObject::Closure { .. }) => CLOSXP,
        Some(RObject::Environment { .. }) => ENVSXP,
        Some(RObject::Promise { .. }) => PROMSXP,
        Some(RObject::Language { .. }) => LANGSXP,
        Some(RObject::Primitive(id)) => gnu_primitive_type(*id),
        Some(RObject::Logical(_)) => LGLSXP,
        Some(RObject::Integer(_)) => INTSXP,
        Some(RObject::Real(_)) => REALSXP,
        Some(RObject::Complex(_)) => CPLXSXP,
        Some(RObject::String(_)) => STRSXP,
        Some(RObject::List(_)) => VECSXP,
        Some(RObject::Expression(_)) => EXPRSXP,
        Some(RObject::Bytecode(_)) => BCODESXP,
        Some(RObject::External(_)) => EXTPTRSXP,
        Some(RObject::WeakRef { .. }) => WEAKREFSXP,
        Some(RObject::Raw(_)) => RAWSXP,
        Some(RObject::S4Object) => S4SXP,
        Some(RObject::Altrep(_)) => ALTREP_SXP,
    }
}

/// Packed-levels encoding bits for character content matching GNU's
/// CHARSXP gp layout: pure-ASCII content carries the ASCII bit
/// regardless of mark, non-ASCII content carries the mark's bits, and
/// unmarked non-ASCII writes zero.
pub(super) fn char_levs(bytes: &[u8], mark: EncMark) -> u32 {
    if bytes.iter().all(|b| *b < 0x80) {
        ASCII_MASK
    } else {
        match mark {
            EncMark::Utf8 => UTF8_MASK,
            EncMark::Latin1 => LATIN1_MASK,
            EncMark::Bytes => BYTES_MASK,
            EncMark::Unknown => 0,
        }
    }
}

/// Decode the administrative flag packing exactly as GNU's UnpackFlags.
pub(super) fn unpack_flags(flags: u32) -> (u32, u32, bool, bool, bool) {
    let type_num = flags & 255;
    let levs = flags >> 12;
    let obj = flags & IS_OBJECT_BIT != 0;
    let attr = flags & HAS_ATTR_BIT != 0;
    let tag = flags & HAS_TAG_BIT != 0;
    (type_num, levs, obj, attr, tag)
}

pub(super) fn version_text(n: i32) -> String {
    format!("{}.{}.{}", n >> 16, (n >> 8) & 255, n & 255)
}

// ---------------------------------------------------------------------------
// Primitive output buffer
// ---------------------------------------------------------------------------

pub(super) struct Buffer {
    pub(super) out: Vec<u8>,
    pub(super) format: WireFormat,
}

impl Buffer {
    pub(super) fn header(version: u32, format: WireFormat, native: NativeEncoding) -> Self {
        let mut writer = Self {
            out: Vec::new(),
            format,
        };
        match format {
            WireFormat::Ascii | WireFormat::AsciiHex => writer.out.extend_from_slice(b"A\n"),
            WireFormat::Binary => writer.out.extend_from_slice(b"B\n"),
            WireFormat::Xdr => writer.out.extend_from_slice(b"X\n"),
        }
        writer.out_int(version as i32);
        writer.out_int(WRITER_VERSION as i32);
        writer.out_int(if version == 2 {
            MIN_READER_V2
        } else {
            MIN_READER_V3
        } as i32);
        if version == 3 {
            let encoding = native.stream_encoding();
            writer.out_int(encoding.len() as i32);
            writer.out_string(encoding.as_bytes());
        }
        writer
    }

    // -- primitive output verbs, dispatched on the container format --

    pub(super) fn out_int(&mut self, i: i32) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                if i == i32::MIN {
                    self.out.extend_from_slice(b"NA\n");
                } else {
                    self.out.extend_from_slice(format!("{i}\n").as_bytes());
                }
            }
            WireFormat::Binary => self.out.extend_from_slice(&i.to_ne_bytes()),
            WireFormat::Xdr => self.out.extend_from_slice(&i.to_be_bytes()),
        }
    }

    pub(super) fn out_real(&mut self, d: f64) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                if d.is_nan() {
                    if d.to_bits() == NA_REAL_BITS {
                        self.out.extend_from_slice(b"NA\n");
                    } else {
                        self.out.extend_from_slice(b"NaN\n");
                    }
                } else if d.is_infinite() {
                    if d < 0.0 {
                        self.out.extend_from_slice(b"-Inf\n");
                    } else {
                        self.out.extend_from_slice(b"Inf\n");
                    }
                } else if self.format == WireFormat::AsciiHex {
                    self.out.extend_from_slice(format_hex_float(d).as_bytes());
                    self.out.push(b'\n');
                } else {
                    self.out.extend_from_slice(format_g16(d).as_bytes());
                    self.out.push(b'\n');
                }
            }
            WireFormat::Binary => self.out.extend_from_slice(&d.to_bits().to_ne_bytes()),
            WireFormat::Xdr => self.out.extend_from_slice(&d.to_bits().to_be_bytes()),
        }
    }

    pub(super) fn out_byte(&mut self, b: u8) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                self.out.extend_from_slice(format!("{b:02x}\n").as_bytes());
            }
            WireFormat::Binary | WireFormat::Xdr => self.out.push(b),
        }
    }

    /// String content exactly as GNU's OutString: escaped with one
    /// trailing newline in the ASCII containers, raw in binary.
    pub(super) fn out_string(&mut self, bytes: &[u8]) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                escape_ascii_string(bytes, &mut self.out);
                self.out.push(b'\n');
            }
            WireFormat::Binary | WireFormat::Xdr => self.out.extend_from_slice(bytes),
        }
    }

    pub(super) fn write_length(&mut self, len: usize) {
        // Long vectors split exactly as GNU's WriteLENGTH; the runtime's
        // vectors never reach the threshold in practice.
        if len > i32::MAX as usize {
            self.out_int(-1);
            let len = len as u64;
            self.out_int((len >> 32) as i32);
            self.out_int(len as i32);
        } else {
            self.out_int(len as i32);
        }
    }
}
