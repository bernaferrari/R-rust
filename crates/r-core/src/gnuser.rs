//! GNU serialization wire format — the byte-exact reader and writer for
//! the streams GNU's `serialize`/`unserialize`/`save`/`load` produce,
//! exactly as src/main/serialize.c arranges. Three container formats
//! share one tokenized object grammar: ASCII text (decimal reals in
//! `%.16g`, hexadecimal reals in `%a` for the asciihex variant), XDR
//! binary big-endian, and native binary little-endian. Versions 2 and 3
//! differ only in the header: version 3 appends the native-encoding
//! declaration version 2 lacks.
//!
//! Reference semantics exactly as GNU: symbols and environments enter
//! the reference table in order of first encounter — a repeated symbol
//! or environment emits a packed REFSXP index rather than a second full
//! encoding. Character content, vectors and pairlists never dedupe.
//!
//! ALTREP vectors write as the dense materialization exactly as GNU's
//! version-2 degradation arranges — a valid version-3 stream carries
//! ordinary vectors wherever ALTREP metadata is unavailable, and the
//! reader recognizes GNU base compact integer sequences and deferred integer
//! strings. It bounds conversion of deferred names across each input stream. Bytecode, external pointers
//! and weak references have no user-reachable encoding in this runtime
//! and degrade to the nil reference exactly as the canonical writer
//! treats unrepresentable objects.

mod altrep;

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::object::{EnvFrame, NA_REAL_BITS, RObject};
use crate::primitive_ids::PrimitiveId;

// Type numbers exactly as GNU's SEXPTYPE enumeration.
const SYMSXP: u32 = 1;
const LISTSXP: u32 = 2;
const CLOSXP: u32 = 3;
const ENVSXP: u32 = 4;
const PROMSXP: u32 = 5;
const LANGSXP: u32 = 6;
const SPECIALSXP: u32 = 7;
const BUILTINSXP: u32 = 8;
const CHARSXP: u32 = 9;
const LGLSXP: u32 = 10;
const INTSXP: u32 = 13;
const REALSXP: u32 = 14;
const CPLXSXP: u32 = 15;
const STRSXP: u32 = 16;
const DOTSXP: u32 = 17;
const VECSXP: u32 = 19;
const EXPRSXP: u32 = 20;
const BCODESXP: u32 = 21;
const EXTPTRSXP: u32 = 22;
const WEAKREFSXP: u32 = 23;
const RAWSXP: u32 = 24;
const S4SXP: u32 = 25;

// Administrative items exactly as GNU's serialization reserves them.
const REFSXP: u32 = 255;
const NILVALUE_SXP: u32 = 254;
const GLOBALENV_SXP: u32 = 253;
const UNBOUNDVALUE_SXP: u32 = 252;
const MISSINGARG_SXP: u32 = 251;
const BASENAMESPACE_SXP: u32 = 250;
const NAMESPACESXP: u32 = 249;
const PACKAGESXP: u32 = 248;
const PERSISTSXP: u32 = 247;
const EMPTYENV_SXP: u32 = 242;
const BASEENV_SXP: u32 = 241;
const ALTREP_SXP: u32 = 238;

// Flag packing exactly as GNU's PackFlags arranges.
const IS_OBJECT_BIT: u32 = 1 << 8;
const HAS_ATTR_BIT: u32 = 1 << 9;
const HAS_TAG_BIT: u32 = 1 << 10;

// CHARSXP encoding bits exactly as GNU's gp layout arranges.
const BYTES_MASK: u32 = 1 << 1;
const LATIN1_MASK: u32 = 1 << 2;
const UTF8_MASK: u32 = 1 << 3;
const ASCII_MASK: u32 = 1 << 6;
const S4_OBJECT_LEVS: u32 = 1 << 4;

/// The R version the writer claims — the runtime's own compatibility
/// version exactly as R.version arranges, packed as GNU's R_VERSION:
/// major * 65536 + minor * 256 + patch.
pub const WRITER_VERSION: u32 = crate::compatibility_target::PACKED_VERSION;
/// Minimum reader versions exactly as GNU hard-codes them — the version
/// that introduced each stream format generation.
const MIN_READER_V2: u32 = 2 * 65536 + 3 * 256;
const MIN_READER_V3: u32 = 3 * 65536 + 5 * 256;
/// The native encoding version 3 streams declare — this runtime is
/// UTF-8 native exactly as the pinned GNU baseline.
const NATIVE_ENCODING: &str = "UTF-8";

/// The container formats exactly as GNU's pstream type lattice arranges.
/// AsciiHex reads identically to Ascii — the distinction lives only in
/// the real-number tokens the writer emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WireFormat {
    Ascii,
    AsciiHex,
    Binary,
    Xdr,
}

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
    // The exponent of the e-style rendering decides the style lattice —
    // and the probe already carries the correctly rounded digits, so a
    // rounding-driven carry into the next decade lands in the right
    // lattice branch exactly as %g arranges.
    let probe = format!("{:.15e}", d);
    let epos = probe.rfind('e').expect("scientific rendering carries e");
    let exp: i32 = probe[epos + 1..]
        .parse()
        .expect("rust scientific exponent parses");
    if (-4..16).contains(&exp) {
        // f style with precision P - 1 - X, trailing zeros stripped.
        let precision = (15 - exp) as usize;
        let body = format!("{d:.precision$}");
        strip_decimal_zeros(body)
    } else {
        // e style with precision P - 1, trailing zeros stripped in the
        // mantissa, exponent reformatted to C's signed padded form.
        let mantissa = strip_decimal_zeros(probe[..epos].to_string());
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

/// C printf's `%a` exactly as glibc arranges: the `0x1` leading digit
/// with up to thirteen hex mantissa digits — trailing zero nibbles
/// stripped, the point stripped when no fraction digits remain — then
/// the binary exponent in signed decimal. Subnormals normalize into the
/// same leading-1 form exactly as glibc renders them.
pub fn format_hex_float(d: f64) -> String {
    let bits = d.to_bits();
    let sign = if bits >> 63 != 0 { "-" } else { "" };
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & 0xf_ffff_ffff_ffff;
    if exp_bits == 0 && frac == 0 {
        return format!("{sign}0x0p+0");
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
            hexits.push(char::from_digit(*nibble, 16).expect("hex digit"));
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
    let shift = exponent - 4 * (frac_part.len() as i32);
    let mut value = mantissa as f64;
    // Scale by the power of two in bounded steps — powi overflows for
    // extreme exponents where the result correctly pins to inf or zero.
    if shift > 0 {
        value *= 2f64.powi(shift.min(2047));
    } else if shift < 0 {
        value /= 2f64.powi((-shift).min(2047));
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
/// GNU's signed-char lattice sends every high-bit byte through octal —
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
// Encode
// ---------------------------------------------------------------------------

/// Reference keys exactly as GNU's object-identity table arranges — but
/// keyed by symbol identity rather than heap object, since the runtime's
/// symbols are per-object spellings of the one interned name GNU would
/// serialize as a single object.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RefKey {
    Sym(crate::intern::SymId),
    Object(ValueId),
}

struct Writer<'h, 'i> {
    heap: &'h Heap,
    interner: &'i SymbolInterner,
    out: Vec<u8>,
    format: WireFormat,
    refs: std::collections::HashMap<RefKey, u32>,
    prim_name: &'i dyn Fn(PrimitiveId) -> Option<String>,
}

impl<'h, 'i> Writer<'h, 'i> {
    // -- primitive output verbs, dispatched on the container format --

    fn out_int(&mut self, i: i32) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                if i == i32::MIN {
                    self.out.extend_from_slice(b"NA\n");
                } else {
                    self.out.extend_from_slice(format!("{i}\n").as_bytes());
                }
            }
            WireFormat::Binary => self.out.extend_from_slice(&i.to_le_bytes()),
            WireFormat::Xdr => self.out.extend_from_slice(&i.to_be_bytes()),
        }
    }

    fn out_real(&mut self, d: f64) {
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
            WireFormat::Binary => self.out.extend_from_slice(&d.to_bits().to_le_bytes()),
            WireFormat::Xdr => self.out.extend_from_slice(&d.to_bits().to_be_bytes()),
        }
    }

    fn out_byte(&mut self, b: u8) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                self.out.extend_from_slice(format!("{b:02x}\n").as_bytes());
            }
            WireFormat::Binary | WireFormat::Xdr => self.out.push(b),
        }
    }

    /// String content exactly as GNU's OutString: escaped with one
    /// trailing newline in the ASCII containers, raw in binary.
    fn out_string(&mut self, bytes: &[u8]) {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                escape_ascii_string(bytes, &mut self.out);
                self.out.push(b'\n');
            }
            WireFormat::Binary | WireFormat::Xdr => self.out.extend_from_slice(bytes),
        }
    }

    // -- reference table exactly as GNU's HashAdd/HashGet lattice --

    fn ref_register(&mut self, key: RefKey) -> u32 {
        if let Some(idx) = self.refs.get(&key) {
            return *idx;
        }
        let idx = self.refs.len() as u32 + 1;
        self.refs.insert(key, idx);
        idx
    }

    fn ref_lookup(&self, key: RefKey) -> Option<u32> {
        self.refs.get(&key).copied()
    }

    fn out_ref_index(&mut self, i: u32) {
        if i > (i32::MAX as u32) >> 8 {
            self.out_int(REFSXP as i32);
            self.out_int(i as i32);
        } else {
            self.out_int(((i << 8) | REFSXP) as i32);
        }
    }

    /// The sentinel vocabulary exactly as GNU's SaveSpecialHook: session
    /// environments and the unbound/missing markers cross as pseudo-items
    /// rather than structure.
    fn special_hook(&self, value: ValueId) -> Option<u32> {
        if value == ValueId::NIL {
            return Some(NILVALUE_SXP);
        }
        if value == ValueId::EMPTY_ENV {
            return Some(EMPTYENV_SXP);
        }
        if value == ValueId::BASE_ENV || self.heap.packages.base_env_id == Some(value) {
            return Some(BASEENV_SXP);
        }
        if value == ValueId::GLOBAL_ENV || self.heap.packages.global_env_id == Some(value) {
            return Some(GLOBALENV_SXP);
        }
        if value == ValueId::UNBOUND {
            return Some(UNBOUNDVALUE_SXP);
        }
        if value == ValueId::MISSING {
            return Some(MISSINGARG_SXP);
        }
        None
    }

    /// The object bit reconstruction — objects carry no dedicated bit in
    /// this runtime, so class presence in the attribute chain is the
    /// honest answer exactly as GNU's bit tracks it.
    fn has_class_attrib(&self, attrib: ValueId) -> bool {
        let mut cursor = attrib;
        for _ in 0..1024 {
            if cursor == ValueId::NIL {
                return false;
            }
            let Some(RObject::Pairlist { cdr, tag, .. }) = self.heap.object(cursor) else {
                return false;
            };
            if let Some(RObject::Symbol { name, .. }) = self.heap.object(*tag)
                && self.interner.symbol_name(*name) == "class"
            {
                return true;
            }
            cursor = *cdr;
        }
        false
    }

    fn write_length(&mut self, len: usize) {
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

    fn write_item(&mut self, value: ValueId) {
        let mut current = value;
        // The chain tail loop exactly as GNU's tailcall arrangement: list
        // and language nodes continue on their CDR, closures on their
        // body — the byte stream is the recursive stream restructured to
        // bound stack depth.
        loop {
            if let Some(code) = self.special_hook(current) {
                self.out_int(code as i32);
                return;
            }
            // Symbols and environments reference-track before any full
            // encoding exactly as GNU's HashGet/HashAdd lattice arranges.
            match self.heap.object(current) {
                Some(RObject::Symbol { name, .. }) => {
                    self.write_sym_item(*name);
                    return;
                }
                Some(RObject::Environment { .. }) => {
                    let key = RefKey::Object(current);
                    if let Some(idx) = self.ref_lookup(key) {
                        self.out_ref_index(idx);
                        return;
                    }
                    self.ref_register(key);
                    self.write_environment(current);
                    return;
                }
                _ => {}
            }
            let Some(slot) = self.heap.get(current) else {
                self.out_int(NILVALUE_SXP as i32);
                return;
            };
            let attrib = slot.attrib;
            let hasattr = attrib != ValueId::NIL;
            let obj_bit = hasattr && self.has_class_attrib(attrib);
            // ALTREP materializes dense exactly as GNU's version-2
            // degradation — the honest content crossing wherever custom
            // ALTREP metadata is unavailable.
            let materialized;
            let body = if let RObject::Altrep(provider) = &slot.body {
                match crate::altrep::validated_materialization(provider.as_ref()) {
                    Some(dense) => {
                        materialized = dense;
                        &materialized
                    }
                    None => &slot.body,
                }
            } else {
                &slot.body
            };
            // Classify before mutating anything — every vector payload
            // clones cheaply through the copy-on-write discipline.
            enum ChainStep {
                None,
                Cdr(ValueId),
            }
            #[allow(clippy::needless_late_init)]
            let step;
            match body {
                RObject::Nil => {
                    self.out_int(NILVALUE_SXP as i32);
                    return;
                }
                RObject::Symbol { .. } | RObject::Environment { .. } => {
                    // Resolved above — unreachable here.
                    return;
                }
                RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
                    let type_num = if matches!(body, RObject::Language { .. }) {
                        LANGSXP
                    } else {
                        LISTSXP
                    };
                    let hastag = *tag != ValueId::NIL;
                    let mut flags = type_num;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    if hastag {
                        flags |= HAS_TAG_BIT;
                    }
                    self.out_int(flags as i32);
                    let (car, cdr, tag) = (*car, *cdr, *tag);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    if hastag {
                        self.write_item(tag);
                    }
                    self.write_item(car);
                    step = ChainStep::Cdr(cdr);
                }
                RObject::Closure { formals, body, env } => {
                    // Closures always carry the tag bit exactly as GNU —
                    // the tag slot channels the environment through the
                    // shared pairlist machinery.
                    let mut flags = CLOSXP | HAS_TAG_BIT;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    let (formals, bodyv, env) = (*formals, *body, *env);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    self.write_item(env);
                    self.write_item(formals);
                    step = ChainStep::Cdr(bodyv);
                }
                RObject::Promise {
                    expr,
                    env,
                    value: v,
                } => {
                    // The promise layout exactly as GNU's cons abuse:
                    // the tag slot carries the environment, car the
                    // value, cdr the expression.
                    let hastag = *env != ValueId::NIL;
                    let mut flags = PROMSXP;
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    if hastag {
                        flags |= HAS_TAG_BIT;
                    }
                    self.out_int(flags as i32);
                    let (expr, env, v) = (*expr, *env, *v);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    if hastag {
                        self.write_item(env);
                    }
                    self.write_item(v);
                    step = ChainStep::Cdr(expr);
                }
                RObject::Primitive(id) => {
                    self.out_int(BUILTINSXP as i32);
                    let name = (self.prim_name)(*id).unwrap_or_default();
                    self.out_int(name.len() as i32);
                    self.out_string(name.as_bytes());
                    return;
                }
                RObject::Logical(items) => {
                    let mut flags = LGLSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_int(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Integer(items) => {
                    let mut flags = INTSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_int(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Real(items) => {
                    let mut flags = REALSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_real(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Complex(items) => {
                    let mut flags = CPLXSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_real(item.r);
                        self.out_real(item.i);
                    }
                    step = ChainStep::None;
                }
                RObject::String(items) => {
                    let mut flags = STRSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_string_element(item);
                    }
                    step = ChainStep::None;
                }
                RObject::Raw(items) => {
                    let mut flags = RAWSXP;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_byte(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::List(items) | RObject::Expression(items) => {
                    let type_num = if matches!(body, RObject::Expression(_)) {
                        EXPRSXP
                    } else {
                        VECSXP
                    };
                    let mut flags = type_num;
                    if obj_bit {
                        flags |= IS_OBJECT_BIT;
                    }
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    self.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_item(item);
                    }
                    step = ChainStep::None;
                }
                RObject::S4Object => {
                    // The S4 object bit in the levels exactly as GNU
                    // serializes S4 objects — attribute slots carry
                    // everything else.
                    let mut flags = S4SXP | (S4_OBJECT_LEVS << 12) | IS_OBJECT_BIT;
                    if hasattr {
                        flags |= HAS_ATTR_BIT;
                    }
                    self.out_int(flags as i32);
                    step = ChainStep::None;
                }
                _ => {
                    // Bytecode, external pointers, weak references and
                    // invalid ALTREP remnants degrade to the nil reference
                    // exactly as the canonical writer treats
                    // unrepresentable objects.
                    self.out_int(NILVALUE_SXP as i32);
                    return;
                }
            }
            match step {
                ChainStep::Cdr(next) => {
                    current = next;
                }
                ChainStep::None => {
                    // Vector content written — attributes follow exactly
                    // as GNU's non-pairlist arrangement.
                    if hasattr {
                        self.write_item(attrib);
                    }
                    return;
                }
            }
        }
    }

    /// A symbol through the reference lattice — the first occurrence in
    /// full, repeats as packed indices exactly as GNU arranges.
    fn write_sym_item(&mut self, name: crate::intern::SymId) {
        let key = RefKey::Sym(name);
        if let Some(idx) = self.ref_lookup(key) {
            self.out_ref_index(idx);
            return;
        }
        self.ref_register(key);
        self.out_int(SYMSXP as i32);
        let text = self.interner.symbol_name(name).as_bytes().to_vec();
        // Symbol printnames are valid UTF-8 by construction — non-ASCII
        // content carries the UTF-8 bit exactly as GNU's UTF-8-native
        // printname marking arranges.
        self.write_charsxp(&text, EncMark::Utf8);
    }

    /// One character-content item exactly as GNU's CHARSXP branch: the
    /// encoding bits in the packed levels, length, then content. ASCII
    /// content carries the ASCII bit; beyond ASCII the interner's mark
    /// selects the encoding bits exactly as GNU's gp arrangement.
    fn write_charsxp(&mut self, bytes: &[u8], mark: EncMark) {
        let levs = char_levs(bytes, mark);
        let flags = CHARSXP | (levs << 12);
        self.out_int(flags as i32);
        self.out_int(bytes.len() as i32);
        self.out_string(bytes);
    }

    fn write_string_element(&mut self, item: InternedStr) {
        let bytes = self.interner.string_bytes(item).to_vec();
        if bytes == b"\0NA" {
            // The NA string sentinel — no levels, negative length exactly
            // as GNU's NA_STRING arrangement.
            self.out_int(CHARSXP as i32);
            self.out_int(-1);
        } else {
            self.write_charsxp(&bytes, self.interner.enc_mark(item));
        }
    }

    fn write_environment(&mut self, value: ValueId) {
        // Namespace environments cross by name exactly as GNU's
        // NAMESPACESXP arrangement — the decoded closure lands in the
        // very namespace the session already knows.
        if let Some(package) = self
            .heap
            .packages
            .package_registry
            .iter()
            .find_map(|(name, env)| (*env == value).then(|| name.clone()))
        {
            self.out_int(NAMESPACESXP as i32);
            // OutStringVec: the zero placeholder, element count, then
            // each element as a full item — the spec's first element is
            // the namespace name the reader resolves.
            self.out_int(0);
            self.out_int(1);
            self.write_charsxp(package.as_bytes(), EncMark::Utf8);
            return;
        }
        let Some(RObject::Environment { frame, enclos }) = self.heap.object(value) else {
            self.out_int(NILVALUE_SXP as i32);
            return;
        };
        self.out_int(ENVSXP as i32);
        self.out_int(0); // locked — no user-reachable lock state crosses
        let enclos = *enclos;
        self.write_item(enclos);
        // The frame crosses as a tagged pairlist chain exactly as GNU's
        // small-environment representation — hash tables are an
        // implementation detail the format never requires. Written inline
        // in frame order the chain is exactly what a heap pairlist of the
        // same bindings produces: flags, tag, value, then the tail cell.
        let entries: Vec<(crate::intern::SymId, ValueId)> = match frame {
            EnvFrame::Hash(map) => map
                .iter()
                .map(|(sym, binding)| (*sym, binding.value))
                .collect(),
            ordered => ordered
                .ordered_bindings()
                .unwrap_or_default()
                .iter()
                .map(|(sym, binding)| (*sym, binding.value))
                .collect(),
        };
        for (sym, value) in &entries {
            self.out_int((LISTSXP | HAS_TAG_BIT) as i32);
            self.write_sym_item(*sym);
            self.write_item(*value);
        }
        self.out_int(NILVALUE_SXP as i32);
        self.out_int(NILVALUE_SXP as i32); // HASHTAB
        let attrib = self
            .heap
            .get(value)
            .map(|s| s.attrib)
            .unwrap_or(ValueId::NIL);
        self.write_item(attrib);
    }
}

/// The packed-levels lattice for character content exactly as GNU's
/// CHARSXP gp bits arrange: pure-ASCII content carries the ASCII bit
/// regardless of mark, content beyond ASCII carries the mark's bits —
/// unmarked non-ASCII writing zero exactly as the native lattice does.
fn char_levs(bytes: &[u8], mark: EncMark) -> u32 {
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

/// Encode one object graph — the RDS single-object shape exactly as
/// GNU's R_Serialize frames it: container magic, version lattice, then
/// the object through the reference-tracked writer.
pub fn encode_rds(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    format: WireFormat,
    version: u32,
    prim_name: &dyn Fn(PrimitiveId) -> Option<String>,
) -> Vec<u8> {
    let mut writer = Writer {
        heap,
        interner,
        out: Vec::new(),
        format,
        refs: std::collections::HashMap::new(),
        prim_name,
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
        writer.out_int(NATIVE_ENCODING.len() as i32);
        writer.out_string(NATIVE_ENCODING.as_bytes());
    }
    writer.write_item(value);
    writer.out
}

// ---------------------------------------------------------------------------
// Decode
// ---------------------------------------------------------------------------

/// One decoded item — character content materializes into the interner
/// side table exactly as GNU's CHARSXP arrangement, everything else into
/// heap objects.
enum Item {
    Object(ValueId),
    Char(InternedStr),
}

struct Reader<'a> {
    string_expansion_remaining: usize,
    bytes: &'a [u8],
    pos: usize,
    format: WireFormat,
    refs: Vec<ValueId>,
}

impl<'a> Reader<'a> {
    fn in_char(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn in_bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    /// One whitespace-delimited word exactly as GNU's InWord: leading
    /// whitespace skips, the terminating whitespace byte is consumed.
    fn in_word(&mut self) -> Option<String> {
        let ascii = matches!(self.format, WireFormat::Ascii | WireFormat::AsciiHex);
        if !ascii {
            return None;
        }
        let mut c = self.in_char()?;
        while c.is_ascii_whitespace() {
            c = self.in_char()?;
        }
        let mut word = Vec::new();
        while !c.is_ascii_whitespace() {
            word.push(c);
            c = match self.in_char() {
                Some(c) => c,
                None => break,
            };
        }
        String::from_utf8(word).ok()
    }

    fn in_int(&mut self) -> Option<i32> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                let word = self.in_word()?;
                if word == "NA" {
                    return Some(i32::MIN);
                }
                // scanf's %d leniency — a sign and digit prefix parses,
                // trailing junk ignored exactly as C arranges.
                let bytes = word.as_bytes();
                let mut end = 0;
                if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
                    end += 1;
                }
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end == 0 || (end == 1 && !bytes[0].is_ascii_digit()) {
                    return None;
                }
                word[..end].parse().ok()
            }
            WireFormat::Binary => {
                let slice = self.in_bytes(4)?;
                Some(i32::from_le_bytes(slice.try_into().ok()?))
            }
            WireFormat::Xdr => {
                let slice = self.in_bytes(4)?;
                Some(i32::from_be_bytes(slice.try_into().ok()?))
            }
        }
    }

    fn in_real(&mut self) -> Option<f64> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                let word = self.in_word()?;
                parse_real_token(&word)
            }
            WireFormat::Binary => {
                let slice = self.in_bytes(8)?;
                Some(f64::from_bits(u64::from_le_bytes(slice.try_into().ok()?)))
            }
            WireFormat::Xdr => {
                let slice = self.in_bytes(8)?;
                Some(f64::from_bits(u64::from_be_bytes(slice.try_into().ok()?)))
            }
        }
    }

    /// String content exactly as GNU's InString: ASCII containers skip
    /// leading whitespace then decode escapes for exactly length bytes;
    /// binary containers read raw.
    fn in_string(&mut self, length: usize) -> Option<Vec<u8>> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                if length == 0 {
                    return Some(Vec::new());
                }
                // Leading whitespace skips with one byte of lookahead
                // exactly as GNU's ungetc arrangement.
                while matches!(self.bytes.get(self.pos), Some(b) if b.is_ascii_whitespace()) {
                    self.pos += 1;
                }
                let mut out = Vec::with_capacity(length);
                while out.len() < length {
                    let c = self.in_char()?;
                    if c != b'\\' {
                        out.push(c);
                        continue;
                    }
                    let e = self.in_char()?;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'v' => out.push(0x0b),
                        b'b' => out.push(0x08),
                        b'r' => out.push(b'\r'),
                        b'f' => out.push(0x0c),
                        b'a' => out.push(0x07),
                        b'\\' => out.push(b'\\'),
                        b'?' => out.push(b'?'),
                        b'\'' => out.push(b'\''),
                        b'"' => out.push(b'"'),
                        b'0'..=b'7' => {
                            // Up to three octal digits exactly as GNU —
                            // the first digit already consumed.
                            let mut d = (e - b'0') as u32;
                            let mut count = 1;
                            while count < 3 {
                                match self.bytes.get(self.pos) {
                                    Some(digit @ b'0'..=b'7') => {
                                        d = d * 8 + (*digit - b'0') as u32;
                                        self.pos += 1;
                                        count += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(d as u8);
                        }
                        other => out.push(other),
                    }
                }
                Some(out)
            }
            WireFormat::Binary | WireFormat::Xdr => self.in_bytes(length).map(|s| s.to_vec()),
        }
    }
}

/// Decode the administrative flag packing exactly as GNU's UnpackFlags.
fn unpack_flags(flags: u32) -> (u32, u32, bool, bool, bool) {
    let type_num = flags & 255;
    let levs = flags >> 12;
    let obj = flags & IS_OBJECT_BIT != 0;
    let attr = flags & HAS_ATTR_BIT != 0;
    let tag = flags & HAS_TAG_BIT != 0;
    (type_num, levs, obj, attr, tag)
}

/// Read one length exactly as GNU's ReadLENGTH — the -1 split encoding
/// for long vectors, negative lengths otherwise rejected.
fn read_length(reader: &mut Reader<'_>) -> Option<usize> {
    let len = reader.in_int()?;
    if len == -1 {
        let upper = reader.in_int()? as u32;
        let lower = reader.in_int()? as u32;
        if upper > 65536 {
            return None;
        }
        usize::try_from((u64::from(upper) << 32) | u64::from(lower)).ok()
    } else if len < 0 {
        None
    } else {
        Some(len as usize)
    }
}

/// The attribute chain reads as an ordinary item exactly as GNU's
/// ReadAttrib arranges — the pairlist validation GNU enforces is a
/// corrupt-stream concern the heap model already structurally answers.
#[allow(clippy::too_many_arguments)]
fn read_attrib(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<ValueId> {
    match read_item(heap, interner, reader, default_env, prim_lookup)? {
        Item::Object(value) => Some(value),
        Item::Char(_) => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn read_object_item(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<ValueId> {
    match read_item(heap, interner, reader, default_env, prim_lookup)? {
        Item::Object(value) => Some(value),
        Item::Char(_) => None,
    }
}

/// One item from the stream exactly as GNU's ReadItem arranges — flags
/// first, then the type-directed payload. Pairlist chains read
/// iteratively exactly as GNU's ReadItem_Iterative arranges, bounding
/// stack depth for long chains.
#[allow(clippy::too_many_arguments)]
fn read_item(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<Item> {
    let flags = reader.in_int()? as u32;
    read_item_with_flags(heap, interner, reader, default_env, prim_lookup, flags)
}

#[allow(clippy::too_many_arguments)]
fn read_item_with_flags(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    flags: u32,
) -> Option<Item> {
    let (type_num, levs, _obj, hasattr, hastag) = unpack_flags(flags);
    match type_num {
        NILVALUE_SXP => return Some(Item::Object(ValueId::NIL)),
        EMPTYENV_SXP => return Some(Item::Object(ValueId::EMPTY_ENV)),
        BASEENV_SXP => {
            return Some(Item::Object(
                heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
            ));
        }
        GLOBALENV_SXP => {
            return Some(Item::Object(
                heap.packages.global_env_id.unwrap_or(default_env),
            ));
        }
        UNBOUNDVALUE_SXP => return Some(Item::Object(ValueId::UNBOUND)),
        MISSINGARG_SXP => return Some(Item::Object(ValueId::MISSING)),
        BASENAMESPACE_SXP => {
            return Some(Item::Object(
                heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
            ));
        }
        REFSXP => {
            let mut index = (flags >> 8) as usize;
            if index == 0 {
                index = reader.in_int()? as usize;
            }
            if index == 0 || index > reader.refs.len() {
                return None;
            }
            return Some(Item::Object(reader.refs[index - 1]));
        }
        SYMSXP => {
            // The print name reads first — registration follows exactly
            // as GNU's installTrChar + AddReadRef ordering arranges.
            let name = match read_item(heap, interner, reader, default_env, prim_lookup)? {
                Item::Char(text) => text,
                Item::Object(_) => return None,
            };
            let text = interner.string_text(name).to_string();
            let sym = interner.intern_symbol(&text);
            let id = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            reader.refs.push(id);
            return Some(Item::Object(id));
        }
        NAMESPACESXP | PACKAGESXP => {
            let name = read_string_vec(heap, interner, reader, default_env, prim_lookup)?;
            let id = heap.packages.package_registry.get(&name).copied()?;
            reader.refs.push(id);
            return Some(Item::Object(id));
        }
        ENVSXP => {
            let _locked = reader.in_int()?;
            // Registration precedes filling exactly as GNU arranges —
            // cyclic environment structure resolves through the table.
            let id = heap.alloc(RObject::Environment {
                frame: EnvFrame::default(),
                enclos: ValueId::EMPTY_ENV,
            });
            reader.refs.push(id);
            let enclos = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            let frame = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            let hashtab = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            let attrib = read_attrib(heap, interner, reader, default_env, prim_lookup)?;
            let base_fallback = heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV);
            if let Some(slot) = heap.get_mut(id) {
                slot.attrib = attrib;
                if let RObject::Environment { enclos: e, .. } = &mut slot.body {
                    // GNU's NULL-enclosure conversion exactly — broken
                    // legacy streams land in base.
                    *e = if enclos == ValueId::NIL {
                        base_fallback
                    } else {
                        enclos
                    };
                }
            }
            // The frame pairlist installs bindings exactly as GNU's
            // frame reconstruction arranges — hash-table buckets merge
            // the same way when a foreign stream carries them.
            install_frame_bindings(heap, interner, id, frame);
            install_hashtab_bindings(heap, interner, id, hashtab);
            return Some(Item::Object(id));
        }
        LISTSXP | LANGSXP | CLOSXP | PROMSXP | DOTSXP => {
            return read_chain(
                heap,
                interner,
                reader,
                default_env,
                prim_lookup,
                type_num,
                hasattr,
                hastag,
            )
            .map(Item::Object);
        }
        _ => {}
    }
    // The non-chain lattice exactly as GNU's ReadItem_Recursive default
    // branch — content first, attributes after.
    let item: Item;
    let mut allocated: Option<ValueId> = None;
    match type_num {
        BUILTINSXP | SPECIALSXP => {
            let length = reader.in_int()?;
            if !(0..=255).contains(&length) {
                return None;
            }
            let name_bytes = reader.in_string(length as usize)?;
            let name = String::from_utf8_lossy(&name_bytes).to_string();
            let prim_id = prim_lookup(&name)?;
            let obj = heap.alloc(RObject::Primitive(prim_id));
            item = Item::Object(obj);
        }
        CHARSXP => {
            let length = reader.in_int()?;
            if length < -1 {
                return None;
            }
            if length == -1 {
                // The NA string sentinel exactly as the interned
                // NUL-prefixed form the rest of the world recognizes.
                let interned = interner.intern_string("\0NA");
                return Some(Item::Char(interned));
            }
            let bytes = reader.in_string(length as usize)?;
            let mark = if levs & UTF8_MASK != 0 {
                EncMark::Utf8
            } else if levs & LATIN1_MASK != 0 {
                EncMark::Latin1
            } else if levs & BYTES_MASK != 0 {
                EncMark::Bytes
            } else {
                EncMark::Unknown
            };
            let interned = interner.intern_bytes_marked(&bytes, mark);
            return Some(Item::Char(interned));
        }
        LGLSXP | INTSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            for _ in 0..len {
                items.push(reader.in_int()?);
            }
            let body = if type_num == LGLSXP {
                RObject::Logical(items)
            } else {
                RObject::Integer(items)
            };
            let id = heap.alloc(body);
            allocated = Some(id);
            item = Item::Object(id);
        }
        REALSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            for _ in 0..len {
                items.push(reader.in_real()?);
            }
            let id = heap.alloc(RObject::Real(items));
            allocated = Some(id);
            item = Item::Object(id);
        }
        CPLXSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            for _ in 0..len {
                let r = reader.in_real()?;
                let i = reader.in_real()?;
                items.push(crate::object::RComplex { r, i });
            }
            let id = heap.alloc(RObject::Complex(items));
            allocated = Some(id);
            item = Item::Object(id);
        }
        STRSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            for _ in 0..len {
                match read_item(heap, interner, reader, default_env, prim_lookup)? {
                    Item::Char(text) => items.push(text),
                    Item::Object(_) => return None,
                }
            }
            let id = heap.alloc(RObject::String(items));
            allocated = Some(id);
            item = Item::Object(id);
        }
        VECSXP | EXPRSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            for _ in 0..len {
                items.push(read_object_item(
                    heap,
                    interner,
                    reader,
                    default_env,
                    prim_lookup,
                )?);
            }
            let body = if type_num == VECSXP {
                RObject::List(items)
            } else {
                RObject::Expression(items)
            };
            let id = heap.alloc(body);
            allocated = Some(id);
            item = Item::Object(id);
        }
        RAWSXP => {
            let len = read_length(reader)?;
            let mut items = Vec::with_capacity(len.min(1 << 22));
            match reader.format {
                WireFormat::Ascii | WireFormat::AsciiHex => {
                    for _ in 0..len {
                        let word = reader.in_word()?;
                        let value = u32::from_str_radix(&word, 16).ok()?;
                        if value > 255 {
                            return None;
                        }
                        items.push(value as u8);
                    }
                }
                WireFormat::Binary | WireFormat::Xdr => {
                    let slice = reader.in_bytes(len)?;
                    items.extend_from_slice(slice);
                }
            }
            let id = heap.alloc(RObject::Raw(items));
            allocated = Some(id);
            item = Item::Object(id);
        }
        S4SXP => {
            let id = heap.alloc(RObject::S4Object);
            allocated = Some(id);
            item = Item::Object(id);
        }
        BCODESXP => {
            let id = read_bytecode(heap, interner, reader, default_env, prim_lookup)?;
            allocated = Some(id);
            item = Item::Object(id);
        }
        ALTREP_SXP => {
            return altrep::read(heap, interner, reader, default_env, prim_lookup)
                .map(Item::Object);
        }
        PERSISTSXP | EXTPTRSXP | WEAKREFSXP => {
            // Persistence hooks, external
            // pointers and weak references have no user-reachable decode
            // in this runtime — the stream is foreign exactly as GNU's
            // unknown-type rejection arranges.
            return None;
        }
        _ => return None,
    }
    // Attributes follow content exactly as GNU's arrangement — CHARSXP
    // returned early above, pairlists never reach here.
    if hasattr {
        let attrib = read_attrib(heap, interner, reader, default_env, prim_lookup)?;
        if let Some(id) = allocated
            && let Some(slot) = heap.get_mut(id)
        {
            slot.attrib = attrib;
        }
    }
    Some(item)
}

/// The iterative chain reader exactly as GNU's ReadItem_Iterative
/// arranges: pairlist-family nodes build in a loop — attributes first,
/// then the tag slot, then the car — the chain closing on the first
/// non-pairlist tail.
#[allow(clippy::too_many_arguments)]
fn read_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    first_type: u32,
    first_hasattr: bool,
    first_hastag: bool,
) -> Option<ValueId> {
    let mut type_num = first_type;
    let mut hasattr = first_hasattr;
    let mut hastag = first_hastag;
    let mut first: Option<ValueId> = None;
    let mut last: Option<ValueId> = None;
    loop {
        // Allocate the chain node with its final type — closure and
        // promise field semantics differ from pairlist nodes exactly as
        // GNU's shared cons layout arranges.
        let id = match type_num {
            LISTSXP | DOTSXP => heap.alloc(RObject::Pairlist {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            LANGSXP => heap.alloc(RObject::Language {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            CLOSXP => heap.alloc(RObject::Closure {
                formals: ValueId::NIL,
                body: ValueId::NIL,
                env: heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
            }),
            PROMSXP => heap.alloc(RObject::Promise {
                expr: ValueId::NIL,
                env: heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
                value: ValueId::NIL,
            }),
            _ => return None,
        };
        if first.is_none() {
            first = Some(id);
        }
        // Link the previous node's tail exactly as the chain arranges —
        // the closure body and promise expression ride the same edge.
        if let Some(prev) = last {
            link_chain_tail(heap, prev, id);
        }
        let attrib = if hasattr {
            read_attrib(heap, interner, reader, default_env, prim_lookup)?
        } else {
            ValueId::NIL
        };
        if attrib != ValueId::NIL
            && let Some(slot) = heap.get_mut(id)
        {
            slot.attrib = attrib;
        }
        let tag_value = if hastag {
            read_object_item(heap, interner, reader, default_env, prim_lookup)?
        } else {
            ValueId::NIL
        };
        let car_value = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
        // Field assignment exactly as the type's layout arranges.
        if let Some(slot) = heap.get_mut(id) {
            match &mut slot.body {
                RObject::Pairlist { car, tag, .. } | RObject::Language { car, tag, .. } => {
                    *car = car_value;
                    *tag = tag_value;
                }
                RObject::Closure { formals, env, .. } => {
                    *formals = car_value;
                    if tag_value != ValueId::NIL {
                        *env = tag_value;
                    }
                }
                RObject::Promise { value, env, .. } => {
                    *value = car_value;
                    if tag_value != ValueId::NIL {
                        *env = tag_value;
                    }
                }
                _ => {}
            }
        }
        last = Some(id);
        // The tail flags decide whether the chain continues — the first
        // non-pairlist tail reads recursively exactly as GNU arranges.
        let next_flags = reader.in_int()? as u32;
        let (next_type, _levs, _obj, next_hasattr, next_hastag) = unpack_flags(next_flags);
        if matches!(next_type, LISTSXP | LANGSXP | CLOSXP | PROMSXP | DOTSXP) {
            type_num = next_type;
            hasattr = next_hasattr;
            hastag = next_hastag;
        } else {
            let tail =
                read_item_with_flags(heap, interner, reader, default_env, prim_lookup, next_flags)?;
            let tail_value = match tail {
                Item::Object(value) => value,
                Item::Char(_) => return None,
            };
            if let Some(prev) = last {
                link_chain_tail(heap, prev, tail_value);
            }
            return first;
        }
    }
}

/// GNU bytecode has its own grammar for constants and shared language cells.
/// A work stack handles nested bytecode and long calls without native recursion.
fn read_bytecode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<ValueId> {
    const REP_DEF: u32 = 244;
    const REP_REF: u32 = 243;
    const ATTR_LANG: u32 = 240;
    const ATTR_LIST: u32 = 239;
    enum Task {
        Code,
        Constants {
            code: Vec<u8>,
            start: usize,
            remaining: usize,
        },
        Cell,
        FinishCell(ValueId),
    }
    let ref_count = usize::try_from(reader.in_int()?).ok()?;
    let mut refs = std::collections::HashMap::new();
    let mut tasks = vec![Task::Code];
    let mut values = Vec::new();
    while let Some(task) = tasks.pop() {
        match task {
            Task::Code => {
                let opcodes = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
                let Some(RObject::Integer(words)) = heap.object(opcodes) else {
                    return None;
                };
                let code = words.iter().flat_map(|word| word.to_le_bytes()).collect();
                let remaining = usize::try_from(reader.in_int()?).ok()?;
                tasks.push(Task::Constants {
                    code,
                    start: values.len(),
                    remaining,
                });
            }
            Task::Constants {
                code,
                start,
                remaining: 0,
            } => {
                let constants = values.split_off(start);
                let chunk = crate::object::BytecodeChunk { code, constants };
                values.push(heap.alloc(RObject::Bytecode(std::rc::Rc::new(chunk))));
            }
            Task::Constants {
                code,
                start,
                remaining,
            } => {
                tasks.push(Task::Constants {
                    code,
                    start,
                    remaining: remaining - 1,
                });
                tasks.push(Task::Cell);
            }
            Task::Cell => {
                let mut kind = reader.in_int()? as u32;
                if kind == BCODESXP {
                    tasks.push(Task::Code);
                    continue;
                }
                if kind == REP_REF {
                    values.push(*refs.get(&reader.in_int()?)?);
                    continue;
                }
                let mut index = None;
                if kind == REP_DEF {
                    let slot = reader.in_int()?;
                    if usize::try_from(slot).ok()? >= ref_count || refs.contains_key(&slot) {
                        return None;
                    }
                    index = Some(slot);
                    kind = reader.in_int()? as u32;
                }
                if matches!(kind, LANGSXP | LISTSXP | ATTR_LANG | ATTR_LIST) {
                    let attrib = if matches!(kind, ATTR_LANG | ATTR_LIST) {
                        read_attrib(heap, interner, reader, default_env, prim_lookup)?
                    } else {
                        ValueId::NIL
                    };
                    let tag = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
                    let node = if matches!(kind, LANGSXP | ATTR_LANG) {
                        RObject::Language {
                            car: ValueId::NIL,
                            cdr: ValueId::NIL,
                            tag,
                        }
                    } else {
                        RObject::Pairlist {
                            car: ValueId::NIL,
                            cdr: ValueId::NIL,
                            tag,
                        }
                    };
                    let node = heap.alloc(node);
                    heap.get_mut(node)?.attrib = attrib;
                    if let Some(index) = index {
                        refs.insert(index, node);
                    }
                    tasks.extend([Task::FinishCell(node), Task::Cell, Task::Cell]);
                } else if index.is_some() {
                    return None;
                } else {
                    values.push(read_object_item(
                        heap,
                        interner,
                        reader,
                        default_env,
                        prim_lookup,
                    )?);
                }
            }
            Task::FinishCell(node) => {
                let tail = values.pop()?;
                let head = values.pop()?;
                match &mut heap.get_mut(node)?.body {
                    RObject::Pairlist { car, cdr, .. } | RObject::Language { car, cdr, .. } => {
                        *car = head;
                        *cdr = tail;
                    }
                    _ => return None,
                }
                values.push(node);
            }
        }
    }
    values.pop()
}

/// Link one chain node's tail edge exactly as the node type's layout
/// arranges — pairlist cdr, closure body, promise expression.
fn link_chain_tail(heap: &mut Heap, node: ValueId, tail: ValueId) {
    // GNU stores the source expression in constant zero. Imported closures
    // execute that expression through the runtime's ordinary JIT entry point.
    // The bytecode object itself stays associated with the closure exactly
    // as GNU's body slot arranges: compiler::disassemble reads the original
    // opcode and constant lattice back, and the collector keeps it alive
    // while the closure is reachable.
    let expr = match heap.object(tail) {
        Some(RObject::Bytecode(chunk)) => chunk.constants.first().copied().unwrap_or(tail),
        _ => tail,
    };
    let bytecode_tail = matches!(heap.object(tail), Some(RObject::Bytecode(_)));
    let mut compiled_closure = false;
    if let Some(slot) = heap.get_mut(node) {
        match &mut slot.body {
            RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. } => *cdr = tail,
            RObject::Closure { body, .. } => {
                *body = expr;
                compiled_closure = bytecode_tail;
            }
            RObject::Promise { expr: value, .. } => *value = expr,
            _ => {}
        }
    }
    if compiled_closure {
        heap.register_compiled_body(node, tail);
    }
}

/// The namespace/package string vector exactly as GNU's InStringVec —
/// the zero placeholder, element count, then elements as items, the
/// first element answering the namespace name.
fn read_string_vec(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<String> {
    if reader.in_int()? != 0 {
        return None;
    }
    let len = reader.in_int()?;
    if len < 1 {
        return None;
    }
    let mut first = None;
    for i in 0..len {
        match read_item(heap, interner, reader, default_env, prim_lookup)? {
            Item::Char(text) => {
                if i == 0 {
                    first = Some(interner.string_text(text).to_string());
                }
            }
            Item::Object(_) => return None,
        }
    }
    first
}

/// Walk a wire frame pairlist inserting each binding exactly as GNU's
/// frame reconstruction arranges.
fn install_frame_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    frame: ValueId,
) {
    let mut cursor = frame;
    for _ in 0..(1 << 20) {
        if cursor == ValueId::NIL || cursor.is_sentinel() {
            break;
        }
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let sym = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => *name,
            _ => break,
        };
        if let Some(slot) = heap.get_mut(env)
            && let RObject::Environment { frame, .. } = &mut slot.body
        {
            frame.insert(sym, car);
        }
        let _ = interner;
        cursor = cdr;
    }
}

/// Walk a wire hash table exactly as GNU's hashtab reconstruction
/// arranges — each bucket a pairlist chain of bindings.
fn install_hashtab_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    hashtab: ValueId,
) {
    let buckets: Vec<ValueId> = match heap.object(hashtab) {
        Some(RObject::List(items)) => items.clone(),
        _ => return,
    };
    for bucket in buckets {
        install_frame_bindings(heap, interner, env, bucket);
    }
}

/// Decode one serialization stream exactly as GNU's R_Unserialize —
/// format magic, version lattice, encoding declaration for version 3,
/// then the object graph. Answers the object and the consumed byte
/// count so connection cursors advance exactly as GNU's streams do;
/// trailing bytes beyond the object are the stream's own affair.
pub fn decode_rds(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<(ValueId, usize)> {
    if bytes.len() < 2 {
        return None;
    }
    let mut pos = 2usize;
    let format = match bytes[0] {
        b'A' => WireFormat::Ascii,
        b'B' => WireFormat::Binary,
        b'X' => WireFormat::Xdr,
        b'\n' if bytes[1] == b'A' => {
            // GNU's gross hack exactly — ASCII unserialize may leave a
            // trailing newline ahead of the next frame in the stream.
            pos = 3;
            WireFormat::Ascii
        }
        _ => return None,
    };
    let mut reader = Reader {
        // Native callers also need a finite limit for deferred string vectors.
        string_expansion_remaining: heap.limits.memory_cap_bytes.map_or(1 << 20, |cap| {
            (cap.saturating_sub(heap.payload_bytes()) / 64).min(1 << 20)
        }),
        bytes,
        pos,
        format,
        refs: Vec::new(),
    };
    let version = reader.in_int()?;
    let _writer_version = reader.in_int()?;
    let _min_reader_version = reader.in_int()?;
    match version {
        2 => {}
        3 => {
            let nelen = reader.in_int()?;
            if !(0..=128).contains(&nelen) {
                return None;
            }
            let encoding = reader.in_string(nelen as usize)?;
            if encoding.contains(&0) {
                return None;
            }
        }
        _ => return None,
    }
    let value = match read_item(heap, interner, &mut reader, default_env, prim_lookup)? {
        Item::Object(value) => value,
        Item::Char(_) => return None,
    };
    Some((value, reader.pos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdr_long_lengths_use_two_32_bit_words() {
        let heap = Heap::new();
        let interner = SymbolInterner::new();
        for (high, low) in [(0u32, 0x8000_0001u32), (1, 7)] {
            let bytes = [u32::MAX, high, low].map(u32::to_be_bytes).concat();
            let length = usize::try_from((u64::from(high) << 32) | u64::from(low)).ok();
            let mut reader = Reader {
                string_expansion_remaining: 0,
                bytes: &bytes,
                pos: 0,
                format: WireFormat::Xdr,
                refs: Vec::new(),
            };
            assert_eq!(read_length(&mut reader), length);
            if let Some(length) = length {
                let mut writer = Writer {
                    heap: &heap,
                    interner: &interner,
                    out: Vec::new(),
                    format: WireFormat::Xdr,
                    refs: Default::default(),
                    prim_name: &|_| None,
                };
                writer.write_length(length);
                assert_eq!(writer.out, bytes);
            }
        }
    }
}
