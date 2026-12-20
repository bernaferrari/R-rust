use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{InternedStr, SymbolInterner};
use crate::object::RObject;

use super::super::number::format_real_scalar_with_scipen;
use super::context::{DeparseCtx, LAYOUT_ATOMIC_C};
use super::names::character_literal;
use super::{DIGITS17, HEXNUMERIC, KEEPINTEGER, KEEPNA, S_COMPAT};

// GNU deparse.c::vector2buff honors the scientific penalty for ordinary
// numbers but always uses "." for the decimal point in R source. Read it
// once per numeric vector, including nested and named vectors.
pub(super) fn deparse_scipen(heap: &Heap) -> i32 {
    heap.eval
        .options
        .iter()
        .find(|(name, _)| name == "scipen")
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Integer(v)) => v.first().copied(),
            Some(RObject::Real(v)) => v
                .first()
                .copied()
                .filter(|x| x.is_finite())
                .map(|x| x as i32),
            _ => None,
        })
        .filter(|&x| x != crate::object::NA_INTEGER)
        .unwrap_or(0)
}

/// The control-aware real formatter: finite values render through %a
/// for hexNumeric and %.17g for digits17 exactly as vector2buff arranges,
/// non-finite values falling to the ordinary encoding either way.
fn deparse_real_opts(v: f64, opts: u32, scipen: i32) -> String {
    if v.is_finite() {
        if opts & HEXNUMERIC != 0 {
            return format_hex_float(v);
        }
        let mut formatted = if opts & DIGITS17 != 0 {
            format_g17(v)
        } else {
            format_real_scalar_with_scipen(v, 15, scipen)
        };
        if opts & S_COMPAT != 0 && !formatted.contains(['.', 'e', 'E']) {
            formatted.push('.');
        }
        return formatted;
    }
    format_real_scalar_with_scipen(v, 15, scipen)
}

/// C99's %a hex-float rendering exactly as glibc arranges — 0x1.8p+0 for
/// 1.5: the leading hex digit one for normal values, thirteen hex digits
/// of trailing precision with trailing zeros trimmed, the binary exponent
/// decimal after p.
fn format_hex_float(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0x0p+0".to_string()
        } else {
            "0x0p+0".to_string()
        };
    }
    let bits = v.to_bits();
    let sign = if bits >> 63 != 0 { "-" } else { "" };
    let exp_bits = ((bits >> 52) & 0x7ff) as i64;
    let mantissa = bits & ((1u64 << 52) - 1);
    let (lead, exponent, fraction) = if exp_bits == 0 {
        // Subnormal: leading digit zero, exponent -1022 exactly as %a arranges.
        (0u64, -1022i64, mantissa)
    } else {
        (1u64, exp_bits - 1023, mantissa)
    };
    // The thirteen hex digits of the 52-bit fraction, trailing zeros
    // trimmed exactly as the default %a precision arranges.
    let mut digits = String::new();
    for shift in (0..13).rev() {
        let nibble = (fraction >> (shift * 4)) & 0xf;
        if let Some(ch) = char::from_digit(nibble as u32, 16) {
            digits.push(ch);
        }
    }
    let trimmed = digits.trim_end_matches('0');
    let frac_part = if trimmed.is_empty() {
        String::new()
    } else {
        format!(".{trimmed}")
    };
    format!("{sign}0x{lead}{frac_part}p{exponent:+}")
}

/// C's %.17g rendering — 17 significant digits, trailing zeros trimmed,
/// the exponent form engaging outside [1e-4, 1e17) exactly as printf arranges.
fn format_g17(v: f64) -> String {
    // Rust's {:e} and fixed formatting never reproduce %g directly, so
    // compose through the scientific rendering at precision 16 and reflow.
    let abs = v.abs();
    if abs != 0.0 && (abs < 1e-4 || abs >= 1e17) {
        let sci = format!("{:.*e}", 16, v);
        // Rust renders 1.0000000000000000e0 — trim trailing zeros in the
        // mantissa exactly as %g arranges, and shape the exponent as e+00.
        let Some((mantissa, exponent)) = sci.split_once('e') else {
            return sci;
        };
        let mantissa = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.')
        } else {
            mantissa
        };
        let exp_value: i64 = exponent.parse().unwrap_or(0);
        format!(
            "{}e{}{:02}",
            mantissa,
            if exp_value < 0 { "-" } else { "+" },
            exp_value.abs()
        )
    } else {
        // Fixed notation at up to 17 significant digits, trailing zeros
        // trimmed. The significant-digit count prices the leading zeros
        // exactly as %g arranges.
        let digits_before = if abs >= 1.0 {
            abs.log10().floor() as i32 + 1
        } else if abs == 0.0 {
            1
        } else {
            0
        };
        let decimals = (17 - digits_before).max(0) as usize;
        let fixed = format!("{:.*}", decimals, v);
        if fixed.contains('.') {
            fixed
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        } else {
            fixed
        }
    }
}

/// GNU's ISNA exactly — the low-word NA payload in either its signaling
/// or arithmetic-quieted form, NaN remaining distinct exactly as
/// R_ext/Arith.h arranges.
fn real_is_na(v: f64) -> bool {
    crate::object::is_na_real(v)
}

/// GNU's integer-element formatting exactly as vector2buff arranges: the
/// typed NA constant prints only when every element is missing, the L
/// suffix rides keepInteger unless S_compatible strips it, and the
/// S_compatible mode wraps the construction in as.integer(). The
/// boolean answers whether the surround applies.
pub(super) fn deparse_int_elements(vals: &[i32], opts: u32) -> (bool, Vec<String>) {
    let add_l = opts & KEEPINTEGER != 0 && opts & S_COMPAT == 0;
    let mut all_na = (opts & KEEPNA != 0) || add_l;
    for &v in vals {
        if v != crate::object::NA_INTEGER {
            all_na = false;
            break;
        }
    }
    let surround = opts & KEEPINTEGER != 0 && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&v| {
            if v == crate::object::NA_INTEGER {
                if all_na {
                    "NA_integer_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if add_l {
                format!("{v}L")
            } else {
                format!("{v}")
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's real-element formatting exactly as vector2buff arranges — the
/// typed NA_real_ prints only when every element is missing (NaN never
/// counting as missing), the S_compatible mode wrapping in as.double.
pub(super) fn deparse_real_elements(vals: &[f64], opts: u32, scipen: i32) -> (bool, Vec<String>) {
    let mut all_na = opts & KEEPNA != 0;
    if opts & KEEPNA != 0 {
        for &v in vals {
            if !real_is_na(v) {
                all_na = false;
                break;
            }
        }
    }
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&v| {
            if real_is_na(v) {
                if all_na {
                    "NA_real_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if v.is_nan() {
                "NaN".to_string()
            } else {
                deparse_real_opts(v, opts, scipen)
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's string-element formatting exactly as vector2buff arranges — the
/// typed NA_character_ prints only when every element is missing, the
/// S_compatible mode wrapping in as.character. The interned missing
/// sentinel carries NUL-prefixed bytes exactly as the string literal
/// helper reads them.
pub(super) fn deparse_string_elements(
    heap: &Heap,
    interner: &SymbolInterner,
    vals: &[InternedStr],
    opts: u32,
) -> (bool, Vec<String>) {
    let all_na = opts & KEEPNA != 0 && vals.iter().all(|&id| interner.string_bytes(id) == b"\0NA");
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&id| {
            if interner.string_bytes(id) == b"\0NA" {
                if all_na {
                    "NA_character_".to_string()
                } else {
                    "NA".to_string()
                }
            } else {
                character_literal(heap, interner, id)
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's complex-element formatting exactly as vector2buff arranges — the
/// typed NA_complex_ prints only when every element is fully missing,
/// partially-missing and non-finite elements render through the
/// complex(real=, imaginary=) constructor, finite elements carrying
/// their sign-joined digits exactly as EncodeComplex arranges.
pub(super) fn deparse_complex_elements(
    vals: &[crate::object::RComplex],
    opts: u32,
    scipen: i32,
) -> (bool, Vec<String>) {
    let na = crate::object::NA_REAL_BITS;
    let mut all_na = opts & KEEPNA != 0;
    if opts & KEEPNA != 0 {
        for z in vals {
            if !(z.r.to_bits() == na) && !(z.i.to_bits() == na) {
                all_na = false;
                break;
            }
        }
    }
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|z| {
            let real_na = z.r.to_bits() == na;
            let imag_na = z.i.to_bits() == na;
            if real_na && imag_na {
                if all_na {
                    "NA_complex_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if z.r.is_nan() || !z.i.is_finite() {
                // GNU's EncodeNonFiniteComplexElement exactly — the
                // constructor carries each part through its own real
                // encoding, NA printing as NA and NaN as NaN.
                let re = if real_na {
                    "NA".to_string()
                } else if z.r.is_nan() {
                    "NaN".to_string()
                } else {
                    deparse_real_opts(z.r, opts, scipen)
                };
                let im = if imag_na {
                    "NA".to_string()
                } else if z.i.is_nan() {
                    "NaN".to_string()
                } else if z.i == f64::INFINITY {
                    "Inf".to_string()
                } else if z.i == f64::NEG_INFINITY {
                    "-Inf".to_string()
                } else {
                    deparse_real_opts(z.i, opts, scipen)
                };
                format!("complex(real={re}, imaginary={im})")
            } else if opts & HEXNUMERIC != 0 && z.r.is_finite() && z.i.is_finite() {
                format!("{} + {}i", format_hex_float(z.r), format_hex_float(z.i))
            } else if z.r.is_infinite() {
                let re = if z.r == f64::INFINITY { "Inf" } else { "-Inf" };
                let sign = if z.i < 0.0 { "-" } else { "+" };
                format!(
                    "{re}{sign}{}i",
                    format_real_scalar_with_scipen(z.i.abs(), 15, scipen)
                )
            } else {
                let sign = if z.i < 0.0 { "-" } else { "+" };
                format!(
                    "{}{sign}{}i",
                    deparse_real_opts(z.r, opts, scipen),
                    deparse_real_opts(z.i.abs(), opts, scipen)
                )
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's c()/surround assembly exactly as vector2buff arranges — length
/// one prints bare unless the S_compatible surround or a nice-names
/// construction forces the constructor, longer vectors always wrapping.
pub(super) fn assemble_atomic(parts: &[String], surround: Option<&str>, need_c: bool) -> String {
    let inner = if need_c {
        format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", "))
    } else {
        parts.join(", ")
    };
    match surround {
        Some(wrapper) => format!("{wrapper}({inner})"),
        None => inner,
    }
}

/// Element-wise deparse of an atomic vector for the named-inline
/// construction — scalar renderings exactly as GNU's c() entries.
pub(super) fn deparse_elements(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<String> {
    let opts = ctx.control;
    match heap.object(value) {
        Some(RObject::Real(vals)) => deparse_real_elements(vals, opts, deparse_scipen(heap)).1,
        Some(RObject::Integer(vals)) => deparse_int_elements(vals, opts).1,
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == crate::object::NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            })
            .collect(),
        Some(RObject::String(vals)) => deparse_string_elements(heap, interner, vals, opts).1,
        Some(RObject::Complex(vals)) => {
            deparse_complex_elements(vals, opts, deparse_scipen(heap)).1
        }
        Some(RObject::Raw(vals)) => vals.iter().map(|v| format!("0x{v:02x}")).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn is_integer_sequence(values: &[i32]) -> bool {
    let [first, second, ..] = values else {
        return false;
    };
    let step = i64::from(*second) - i64::from(*first);
    step.abs() == 1
        && !values.contains(&crate::object::NA_INTEGER)
        && values
            .windows(2)
            .all(|pair| i64::from(pair[1]) - i64::from(pair[0]) == step)
}
