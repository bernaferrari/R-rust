//! GNU serialization wire format — the byte-exact reader and writer for
//! the streams GNU's `serialize`/`unserialize`/`save`/`load` produce,
//! exactly as src/main/serialize.c arranges. Three container formats
//! share one tokenized object grammar: ASCII text (decimal reals in
//! `%.16g`, hexadecimal reals in `%a` for the asciihex variant), XDR
//! binary big-endian, and native binary little-endian. Versions 2 and 3
//! differ in the native-encoding declaration and ALTREP support.
//!
//! Reference semantics exactly as GNU: symbols and environments enter
//! the reference table in order of first encounter — a repeated symbol
//! or environment emits a packed REFSXP index rather than a second full
//! encoding. Character content, vectors and pairlists never dedupe.
//!
//! Version 3 preserves compact integer sequences. Version 2 and other
//! ALTREP providers use dense vectors. The reader also recognizes GNU's
//! deferred integer strings and bounds eager expansion per stream.

mod altrep;

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::object::{EnvFrame, ExternalPointer, NA_REAL_BITS, RObject, TaggedResource};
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

// Byte-code constant-cell administrative types exactly as GNU's
// WriteBCLang/ReadBCLang lattice arranges.
const BCREPDEF: u32 = 244;
const BCREPREF: u32 = 243;
const ATTRLANGSXP: u32 = 240;
const ATTRLISTSXP: u32 = 239;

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
const S4_OBJECT_BIT: u32 = S4_OBJECT_LEVS << 12;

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

/// Persistent-name callback exactly as GNU's OutPersistHookFunc shape. The
/// namer is consulted only for reference objects (environments, external
/// pointers and weak references); returning a non-empty string vector emits
/// PERSISTSXP instead of the object's structure.
pub type PersistentNamer<'a> = dyn Fn(ValueId) -> Option<Vec<String>> + 'a;

/// Persistent-restore callback exactly as GNU's InPersistHookFunc shape. The
/// hook receives the complete persistent string vector and answers the object
/// identity it denotes.
pub type PersistentResolver<'a> = dyn Fn(&[String]) -> Option<ValueId> + 'a;

pub const GNU_BC_MIN_VERSION: i32 = 9;
pub const GNU_BC_VERSION: i32 = 12;

pub type RestoreHook<'a> = dyn Fn(&mut Heap, &mut SymbolInterner, ValueId) -> Option<ValueId> + 'a;

/// Package databases resolve placeholder identities without evaluation.
/// A public lazyLoadDBfetch hook receives the actual serialized string
/// vector and runs in the owning session at the point it is encountered.
#[derive(Clone, Copy)]
pub enum PersistentRestore<'a> {
    Lookup(&'a PersistentResolver<'a>),
    Hook(&'a RestoreHook<'a>),
}

/// Reference keys exactly as GNU's object-identity table arranges — but
/// keyed by symbol identity rather than heap object, since the runtime's
/// symbols are per-object spellings of the one interned name GNU would
/// serialize as a single object.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RefKey<'i> {
    Sym(&'i str),
    Object(ValueId),
}

struct Writer<'h, 'i> {
    version: u32,
    heap: &'h Heap,
    interner: &'i SymbolInterner,
    out: Vec<u8>,
    format: WireFormat,
    refs: std::collections::HashMap<RefKey<'i>, u32>,
    prim_name: &'i dyn Fn(PrimitiveId) -> Option<String>,
    persistent_namer: Option<&'i PersistentNamer<'i>>,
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

    fn ref_register(&mut self, key: RefKey<'i>) -> u32 {
        if let Some(idx) = self.refs.get(&key) {
            return *idx;
        }
        let idx = self.refs.len() as u32 + 1;
        self.refs.insert(key, idx);
        idx
    }

    fn ref_lookup(&self, key: RefKey<'i>) -> Option<u32> {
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
        if self.heap.packages.base_namespace_id == Some(value) {
            return Some(BASENAMESPACE_SXP);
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

    /// GNU base ALTREP info is a three-cell pairlist. Its two symbols
    /// share reference indexes with ordinary symbols elsewhere in the graph.
    fn write_integer_sequence(
        &mut self,
        sequence: &crate::altrep::CompactSeq,
        attrib: ValueId,
        flags: u32,
    ) {
        self.out_int((ALTREP_SXP | flags) as i32);
        for name in ["compact_intseq", "base"] {
            self.out_int(LISTSXP as i32);
            self.write_symbol_name(name);
        }
        self.out_int(LISTSXP as i32);
        self.out_int(INTSXP as i32);
        self.out_int(1);
        self.out_int(INTSXP as i32);
        self.out_int(NILVALUE_SXP as i32);
        self.out_int(REALSXP as i32);
        self.out_int(3);
        self.out_real(sequence.length() as f64);
        self.out_real(f64::from(sequence.first()));
        self.out_real(f64::from(sequence.increment()));
        self.write_item(attrib);
    }

    fn write_item(&mut self, value: ValueId) {
        let mut current = value;
        // The chain tail loop exactly as GNU's tailcall arrangement: list
        // and language nodes continue on their CDR, closures on their
        // body — the byte stream is the recursive stream restructured to
        // bound stack depth.
        loop {
            // Persistent references precede even the special-environment
            // sentinel lattice exactly as GNU's GetPersistentName call does;
            // the hook itself is responsible for declining those special
            // objects. Registration happens before the PERSISTSXP token so a
            // repeated persistent object crosses as an ordinary reference.
            if let Some(namer) = self.persistent_namer {
                let eligible = matches!(
                    self.heap.object(current),
                    Some(RObject::Environment { .. })
                        | Some(RObject::External(_))
                        | Some(RObject::WeakRef { .. })
                );
                if eligible
                    && let Some(names) = namer(current)
                    && !names.is_empty()
                {
                    self.ref_register(RefKey::Object(current));
                    self.out_int(PERSISTSXP as i32);
                    self.write_string_vec(&names);
                    return;
                }
            }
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
                Some(RObject::External(payload))
                    if payload.is::<ExternalPointer>() || payload.is::<TaggedResource>() =>
                {
                    let key = RefKey::Object(current);
                    if let Some(idx) = self.ref_lookup(key) {
                        self.out_ref_index(idx);
                        return;
                    }
                    self.ref_register(key);
                }
                Some(RObject::WeakRef { .. }) => {
                    let key = RefKey::Object(current);
                    if let Some(idx) = self.ref_lookup(key) {
                        self.out_ref_index(idx);
                        return;
                    }
                    self.ref_register(key);
                }
                _ => {}
            }
            let Some(slot) = self.heap.get(current) else {
                self.out_int(NILVALUE_SXP as i32);
                return;
            };
            let attrib = slot.attrib;
            let hasattr = attrib != ValueId::NIL;
            // The S4 marker is bit 4 of the gp word, independent of both
            // the storage type and the presence of a class attribute.
            // Reference tokens, symbols and environments bypass this path.
            let mut flags = if slot.flags.s4 { S4_OBJECT_BIT } else { 0 };
            if hasattr && self.has_class_attrib(attrib) {
                flags |= IS_OBJECT_BIT;
            }
            if self.version == 3 {
                let sequence = match &slot.body {
                    RObject::Altrep(provider) => provider.compact_integer_sequence().cloned(),
                    RObject::Integer(values)
                        if slot.compact_integer_sequence && values.len() > 1 =>
                    {
                        crate::altrep::CompactSeq::int_range(values[0], values[values.len() - 1])
                            .filter(|range| {
                                // Provenance permits the compact encoding, but the
                                // current payload must still match it in full.
                                range.length() == values.len()
                                    && values.windows(2).all(|pair| {
                                        pair[0].checked_add(range.increment()) == Some(pair[1])
                                    })
                            })
                    }
                    _ => None,
                };
                if let Some(sequence) = sequence {
                    self.write_integer_sequence(&sequence, attrib, flags);
                    return;
                }
            }
            // ALTREP always writes its own attribute item. All other
            // regular nodes use the optional attribute bit.
            if hasattr {
                flags |= HAS_ATTR_BIT;
            }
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
                    } else if slot.flags.dots {
                        DOTSXP
                    } else {
                        LISTSXP
                    };
                    let hastag = *tag != ValueId::NIL;
                    flags |= type_num;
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
                    self.out_int((CLOSXP | HAS_TAG_BIT | flags) as i32);
                    // A deserialized compiled closure keeps the source
                    // expression in its body slot and the original BCODESXP
                    // in the compiled-body side table. GNU's BODY
                    // slot is the bytecode object itself, so the wire form
                    // must prefer that association whenever it exists.
                    let bodyv = self.heap.compiled_body(current).unwrap_or(*body);
                    let (formals, env) = (*formals, *env);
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
                    flags |= PROMSXP;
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
                    self.out_int((BUILTINSXP | flags) as i32);
                    let name = (self.prim_name)(*id).unwrap_or_default();
                    self.out_int(name.len() as i32);
                    self.out_string(name.as_bytes());
                    step = ChainStep::None;
                }
                RObject::Logical(items) => {
                    self.out_int((LGLSXP | flags) as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_int(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Integer(items) => {
                    self.out_int((INTSXP | flags) as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_int(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Real(items) => {
                    self.out_int((REALSXP | flags) as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_real(*item);
                    }
                    step = ChainStep::None;
                }
                RObject::Complex(items) => {
                    self.out_int((CPLXSXP | flags) as i32);
                    self.write_length(items.len());
                    for item in items {
                        self.out_real(item.r);
                        self.out_real(item.i);
                    }
                    step = ChainStep::None;
                }
                RObject::String(items) => {
                    self.out_int((STRSXP | flags) as i32);
                    self.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_string_element(item);
                    }
                    step = ChainStep::None;
                }
                RObject::Raw(items) => {
                    self.out_int((RAWSXP | flags) as i32);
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
                    self.out_int((type_num | flags) as i32);
                    self.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_item(item);
                    }
                    step = ChainStep::None;
                }
                RObject::Bytecode(chunk) => {
                    self.out_int((BCODESXP | flags) as i32);
                    let chunk = chunk.clone();
                    self.write_bc(&chunk);
                    step = ChainStep::None;
                }
                RObject::External(payload) => {
                    if let Some(pointer) = payload.downcast_ref::<ExternalPointer>() {
                        let (protected, tag) = (pointer.protected, pointer.tag);
                        self.out_int((EXTPTRSXP | flags) as i32);
                        self.write_item(protected);
                        self.write_item(tag);
                    } else if let Some(resource) = payload.downcast_ref::<TaggedResource>() {
                        // The wire format carries no address. Decoding creates
                        // a normal ExternalPointer, never a live resource.
                        let tag = resource.tag;
                        self.out_int((EXTPTRSXP | flags) as i32);
                        self.write_item(ValueId::NIL);
                        self.write_symbol_name(tag);
                    } else {
                        self.out_int(NILVALUE_SXP as i32);
                        return;
                    }
                    step = ChainStep::None;
                }
                RObject::WeakRef { .. } => {
                    // GNU serializes only the weakref shell; key, value and
                    // finalizer deliberately do not cross the wire.
                    self.out_int((WEAKREFSXP | flags) as i32);
                    step = ChainStep::None;
                }
                RObject::S4Object => {
                    self.out_int((S4SXP | flags) as i32);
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

    /// Write one BCODESXP payload exactly as GNU's WriteBC: the repeat-table
    /// size first, then the decoded integer opcode vector and constants.
    /// Repeated language/pairlist cells receive BCREPDEF/BCREPREF tokens in
    /// the constants grammar instead of expanding duplicate subgraphs.
    fn write_bc(&mut self, chunk: &std::rc::Rc<crate::object::BytecodeChunk>) {
        let repeated = scan_bc_repeated_cells(self.heap, chunk);
        let mut indexes = std::collections::HashMap::new();
        let mut next_index = 0i32;
        self.out_int((repeated.len() + 1) as i32);
        self.write_bc1(chunk, &repeated, &mut indexes, &mut next_index);
    }

    fn write_bc1(
        &mut self,
        chunk: &std::rc::Rc<crate::object::BytecodeChunk>,
        repeated: &std::collections::HashSet<ValueId>,
        indexes: &mut std::collections::HashMap<ValueId, i32>,
        next_index: &mut i32,
    ) {
        // The serialized instruction stream is GNU's decoded integer vector,
        // never the host's threaded-code pointers. The pure representation
        // stores those decoded i32 words in little-endian bytes.
        self.out_int(INTSXP as i32);
        let words = chunk.code.len() / 4;
        self.write_length(words);
        for word in chunk.code.as_chunks::<4>().0 {
            self.out_int(i32::from_le_bytes(*word));
        }
        self.out_int(chunk.constants.len() as i32);
        let constants = chunk.constants.clone();
        for constant in constants {
            match self.heap.object(constant) {
                Some(RObject::Bytecode(nested)) => {
                    self.out_int(BCODESXP as i32);
                    let nested = nested.clone();
                    self.write_bc1(&nested, repeated, indexes, next_index);
                }
                Some(RObject::Language { .. }) | Some(RObject::Pairlist { .. }) => {
                    self.write_bc_lang(constant, repeated, indexes, next_index);
                }
                other => {
                    self.out_int(gnu_typeof_value(other) as i32);
                    self.write_item(constant);
                }
            }
        }
    }

    fn write_bc_lang(
        &mut self,
        value: ValueId,
        repeated: &std::collections::HashSet<ValueId>,
        indexes: &mut std::collections::HashMap<ValueId, i32>,
        next_index: &mut i32,
    ) {
        let Some(slot) = self.heap.get(value) else {
            self.out_int(0);
            self.write_item(value);
            return;
        };
        let (is_language, car, cdr, tag) = match &slot.body {
            RObject::Language { car, cdr, tag } => (true, *car, *cdr, *tag),
            RObject::Pairlist { car, cdr, tag } => (false, *car, *cdr, *tag),
            _ => {
                self.out_int(0);
                self.write_item(value);
                return;
            }
        };
        if repeated.contains(&value) {
            if let Some(index) = indexes.get(&value) {
                self.out_int(BCREPREF as i32);
                self.out_int(*index);
                return;
            }
            let index = *next_index;
            *next_index += 1;
            indexes.insert(value, index);
            self.out_int(BCREPDEF as i32);
            self.out_int(index);
        }
        let attrib = slot.attrib;
        let hasattr = attrib != ValueId::NIL;
        let type_num = match (is_language, hasattr) {
            (true, true) => ATTRLANGSXP,
            (false, true) => ATTRLISTSXP,
            (true, false) => LANGSXP,
            (false, false) => LISTSXP,
        };
        self.out_int(type_num as i32);
        if hasattr {
            self.write_item(attrib);
        }
        self.write_item(tag);
        self.write_bc_lang(car, repeated, indexes, next_index);
        self.write_bc_lang(cdr, repeated, indexes, next_index);
    }

    /// Persistent and namespace string vectors exactly as GNU's OutStringVec:
    /// the zero names placeholder, element count, then each CHARSXP as a full
    /// stream item.
    fn write_string_vec(&mut self, values: &[String]) {
        self.out_int(0);
        self.write_length(values.len());
        for value in values {
            self.write_charsxp(value.as_bytes(), EncMark::Utf8);
        }
    }

    /// A symbol through the reference lattice — the first occurrence in
    /// full, repeats as packed indices exactly as GNU arranges.
    fn write_sym_item(&mut self, name: crate::intern::SymId) {
        self.write_symbol_name(self.interner.symbol_name(name));
    }

    fn write_symbol_name(&mut self, name: &'i str) {
        let key = RefKey::Sym(name);
        if let Some(idx) = self.ref_lookup(key) {
            self.out_ref_index(idx);
            return;
        }
        self.ref_register(key);
        self.out_int(SYMSXP as i32);
        // Symbol printnames are valid UTF-8 by construction — non-ASCII
        // content carries the UTF-8 bit exactly as GNU's UTF-8-native
        // printname marking arranges.
        self.write_charsxp(name.as_bytes(), EncMark::Utf8);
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
            // The first spec element is the namespace name the reader
            // resolves. Version metadata is a namespace-loader refinement;
            // GNU's one-element form is valid for the registry lookup here.
            self.write_string_vec(&[package]);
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
                .entries()
                .map(|(sym, binding)| (sym, binding.value))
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

/// Count language/pairlist cell occurrences inside one bytecode constant
/// graph exactly as GNU's ScanForCircles arranges. A cell's children are
/// scanned only on its first encounter; repetition itself is what the wire
/// grammar must preserve, and that rule also makes cyclic graphs finite.
fn scan_bc_repeated_cells(
    heap: &Heap,
    chunk: &std::rc::Rc<crate::object::BytecodeChunk>,
) -> std::collections::HashSet<ValueId> {
    fn visit(
        heap: &Heap,
        value: ValueId,
        counts: &mut std::collections::HashMap<ValueId, usize>,
        worklist: &mut Vec<ValueId>,
    ) {
        match heap.object(value) {
            Some(RObject::Language { .. }) | Some(RObject::Pairlist { .. }) => {
                let count = counts.entry(value).or_insert(0);
                *count += 1;
                if *count == 1 {
                    worklist.push(value);
                }
            }
            Some(RObject::Bytecode(nested)) => {
                for constant in nested.constants.iter().copied() {
                    visit(heap, constant, counts, worklist);
                }
            }
            _ => {}
        }
    }

    let mut counts = std::collections::HashMap::new();
    let mut worklist = Vec::new();
    for constant in chunk.constants.iter().copied() {
        visit(heap, constant, &mut counts, &mut worklist);
    }
    while let Some(value) = worklist.pop() {
        match heap.object(value) {
            Some(RObject::Language { car, cdr, .. }) | Some(RObject::Pairlist { car, cdr, .. }) => {
                visit(heap, *car, &mut counts, &mut worklist);
                visit(heap, *cdr, &mut counts, &mut worklist);
            }
            Some(RObject::Bytecode(nested)) => {
                for constant in nested.constants.iter().copied() {
                    visit(heap, constant, &mut counts, &mut worklist);
                }
            }
            _ => {}
        }
    }
    counts
        .into_iter()
        .filter_map(|(value, count)| (count > 1).then_some(value))
        .collect()
}

fn gnu_typeof_value(body: Option<&RObject>) -> u32 {
    match body {
        None | Some(RObject::Nil) => 0,
        Some(RObject::Symbol { .. }) => SYMSXP,
        Some(RObject::Pairlist { .. }) => LISTSXP,
        Some(RObject::Closure { .. }) => CLOSXP,
        Some(RObject::Environment { .. }) => ENVSXP,
        Some(RObject::Promise { .. }) => PROMSXP,
        Some(RObject::Language { .. }) => LANGSXP,
        Some(RObject::Primitive(_)) => BUILTINSXP,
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
        version,
        heap,
        interner,
        out: Vec::new(),
        format,
        refs: std::collections::HashMap::new(),
        prim_name,
        persistent_namer: None,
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

/// Encode with GNU's persistent-name hook. This is the lazyload writer's
/// entry point; ordinary serialize keeps the hook-free behavior above.
#[allow(clippy::too_many_arguments)]
pub fn encode_rds_with_persistent_namer(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    format: WireFormat,
    version: u32,
    prim_name: &dyn Fn(PrimitiveId) -> Option<String>,
    persistent_namer: Option<&PersistentNamer<'_>>,
) -> Vec<u8> {
    // The header framing is deliberately shared by construction: write the
    // object with a provisional writer, then replace the hook field. Keeping
    // one small wrapper avoids diverging container behavior.
    let mut writer = Writer {
        version,
        heap,
        interner,
        out: Vec::new(),
        format,
        refs: std::collections::HashMap::new(),
        prim_name,
        persistent_namer,
    };
    match format {
        WireFormat::Ascii | WireFormat::AsciiHex => writer.out.extend_from_slice(
            b"A
",
        ),
        WireFormat::Binary => writer.out.extend_from_slice(
            b"B
",
        ),
        WireFormat::Xdr => writer.out.extend_from_slice(
            b"X
",
        ),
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
    // Includes buffers for enclosing lists until their heap slots exist.
    pending_bytes: usize,
    string_expansion_remaining: usize,
    input: &'a mut dyn std::io::BufRead,
    len: usize,
    word: [u8; 128],
    pos: usize,
    format: WireFormat,
    refs: Vec<ValueId>,
    persistent_resolver: Option<PersistentRestore<'a>>,
}

impl<'a> Reader<'a> {
    fn peek(&mut self) -> Option<u8> {
        if self.pos == self.len {
            return None;
        }
        self.input.fill_buf().ok()?.first().copied()
    }

    fn in_char(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.input.consume(1);
        self.pos += 1;
        Some(byte)
    }

    fn read_into(&mut self, dst: &mut [u8]) -> Option<()> {
        let end = self.pos.checked_add(dst.len())?;
        if end > self.len {
            return None;
        }
        self.input.read_exact(dst).ok()?;
        self.pos = end;
        Some(())
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut dst = [0; N];
        self.read_into(&mut dst)?;
        Some(dst)
    }

    /// GNU InWord uses a 128-byte buffer for integers, reals and raw bytes.
    /// Keep the token across refills and consume one terminating separator.
    fn in_word(&mut self) -> Option<&str> {
        while self.peek()?.is_ascii_whitespace() {
            self.in_char()?;
        }
        let mut n = 0;
        while self.pos < self.len {
            let b = self.in_char()?;
            if b.is_ascii_whitespace() {
                break;
            }
            if n == self.word.len() - 1 {
                return None;
            }
            self.word[n] = b;
            n += 1;
        }
        std::str::from_utf8(&self.word[..n]).ok()
    }

    /// A vector cannot contain more elements than the remaining wire data
    /// can encode. Admit both the new payload and its unfinished containers
    /// before reserving. Children can allocate while a parent is still local.
    fn vector<T>(
        &mut self,
        heap: &Heap,
        len: usize,
        binary_width: usize,
        payload_width: usize,
    ) -> Option<Vec<T>> {
        let min_width = match self.format {
            WireFormat::Binary | WireFormat::Xdr => binary_width,
            WireFormat::Ascii | WireFormat::AsciiHex => 1,
        };
        if len > self.len.checked_sub(self.pos)? / min_width {
            return None;
        }
        let requested = self
            .pending_bytes
            .checked_add(len.checked_mul(payload_width)?)?;
        heap.check_allocation(requested, 1).ok()?;
        let mut values = Vec::new();
        values.try_reserve_exact(len).ok()?;
        self.pending_bytes = requested;
        Some(values)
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
                let slice = self.fixed::<4>()?;
                Some(i32::from_le_bytes(slice))
            }
            WireFormat::Xdr => {
                let slice = self.fixed::<4>()?;
                Some(i32::from_be_bytes(slice))
            }
        }
    }

    fn in_real(&mut self) -> Option<f64> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                let word = self.in_word()?;
                parse_real_token(word)
            }
            WireFormat::Binary => {
                let slice = self.fixed::<8>()?;
                Some(f64::from_bits(u64::from_le_bytes(slice)))
            }
            WireFormat::Xdr => {
                let slice = self.fixed::<8>()?;
                Some(f64::from_bits(u64::from_be_bytes(slice)))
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
                while self.peek()?.is_ascii_whitespace() {
                    self.in_char()?;
                }
                // Escapes can only shrink the encoded string.
                if length > self.len.checked_sub(self.pos)? {
                    return None;
                }
                let mut out = Vec::new();
                out.try_reserve_exact(length).ok()?;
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
                                match self.peek() {
                                    Some(digit @ b'0'..=b'7') => {
                                        d = d * 8 + (digit - b'0') as u32;
                                        self.in_char()?;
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
            WireFormat::Binary | WireFormat::Xdr => {
                if length > self.len.checked_sub(self.pos)? {
                    return None;
                }
                let mut data = Vec::new();
                data.try_reserve_exact(length).ok()?;
                data.resize(length, 0);
                self.read_into(&mut data)?;
                Some(data)
            }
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
impl Heap {
    // There is no evaluator checkpoint or collection while an RDS graph is
    // incomplete. Enforce the host's live-node budget before growing the arena,
    // including on the way back out of nested lists.
    fn check_decode_node(&self) -> Option<()> {
        self.limits
            .node_cap
            .is_none_or(|cap| self.live_count() < cap)
            .then_some(())
    }

    fn alloc_decoded(&mut self, body: RObject) -> Option<ValueId> {
        self.check_decode_node()?;
        Some(self.alloc(body))
    }
}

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

fn read_item_with_flags(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    flags: u32,
) -> Option<Item> {
    // A public fetch may target arbitrary bytes. Check before descending
    // again, including nested types reached through an iterative chain.
    if matches!(reader.persistent_resolver, Some(PersistentRestore::Hook(_)))
        && crate::eval::traversal_stack_remaining(heap) == 0
    {
        return None;
    }
    let (type_num, levs, _obj, hasattr, _) = unpack_flags(flags);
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
                heap.packages
                    .base_namespace_id
                    .or(heap.packages.base_env_id)
                    .unwrap_or(ValueId::BASE_ENV),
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
            heap.check_decode_node()?;
            let id = heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL);
            reader.refs.push(id);
            return Some(Item::Object(id));
        }
        PERSISTSXP => {
            let names = read_string_vec_items(heap, interner, reader, default_env, prim_lookup)?;
            let value = match reader.persistent_resolver? {
                PersistentRestore::Lookup(resolve) => {
                    let bytes = names.iter().try_fold(reader.pending_bytes, |total, id| {
                        total
                            .checked_add(size_of::<String>() + size_of::<InternedStr>())?
                            .checked_add(interner.string_text(*id).len())
                    })?;
                    heap.check_allocation(bytes, 1).ok()?;
                    let strings = names
                        .iter()
                        .map(|id| interner.string_text(*id).to_owned())
                        .collect::<Vec<_>>();
                    resolve(&strings)?
                }
                PersistentRestore::Hook(restore) => {
                    // The codec buffer and unfinished parent vectors remain
                    // live while the hook can allocate and fetch recursively.
                    let _parents = heap.reserve_diagnostic(reader.pending_bytes).ok()?;
                    let keys = heap.alloc_decoded(RObject::String(names))?;
                    restore(heap, interner, keys)?
                }
            };
            reader.refs.push(value);
            return Some(Item::Object(value));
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
            let id = heap.alloc_decoded(RObject::Environment {
                frame: EnvFrame::default(),
                enclos: ValueId::EMPTY_ENV,
            })?;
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
            return read_chain(heap, interner, reader, default_env, prim_lookup, flags)
                .map(Item::Object);
        }
        _ => {}
    }
    // The non-chain lattice exactly as GNU's ReadItem_Recursive default
    // branch — content first, attributes after.
    let enclosing_bytes = reader.pending_bytes;
    let id = match type_num {
        EXTPTRSXP => {
            // Registration precedes the protected/tag items exactly as GNU,
            // preserving cyclic reference topology. The process address never
            // crosses; the portable payload carries only the two object edges.
            let id = heap.alloc_decoded(RObject::External(std::rc::Rc::new(ExternalPointer {
                protected: ValueId::NIL,
                tag: ValueId::NIL,
            })))?;
            reader.refs.push(id);
            let protected = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            let tag = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            if let Some(slot) = heap.get_mut(id) {
                slot.body = RObject::External(std::rc::Rc::new(ExternalPointer { protected, tag }));
            }
            id
        }
        WEAKREFSXP => {
            let id = heap.alloc_decoded(RObject::WeakRef {
                key: ValueId::NIL,
                value: ValueId::NIL,
                finalizer: ValueId::NIL,
                on_exit: false,
            })?;
            reader.refs.push(id);
            id
        }
        BUILTINSXP | SPECIALSXP => {
            let length = reader.in_int()?;
            if !(0..=255).contains(&length) {
                return None;
            }
            let name_bytes = reader.in_string(length as usize)?;
            let name = String::from_utf8_lossy(&name_bytes).to_string();
            let prim_id = prim_lookup(&name)?;
            heap.alloc_decoded(RObject::Primitive(prim_id))?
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
            heap.check_allocation(reader.pending_bytes.checked_add(length as usize)?, 1)
                .ok()?;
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
            let mut items = reader.vector(heap, len, 4, 4)?;
            for _ in 0..len {
                items.push(reader.in_int()?);
            }
            let body = if type_num == LGLSXP {
                RObject::Logical(items)
            } else {
                RObject::Integer(items)
            };
            heap.alloc_decoded(body)?
        }
        REALSXP => {
            let len = read_length(reader)?;
            let mut items = reader.vector(heap, len, 8, 8)?;
            for _ in 0..len {
                items.push(reader.in_real()?);
            }
            heap.alloc_decoded(RObject::Real(items))?
        }
        CPLXSXP => {
            let len = read_length(reader)?;
            let mut items = reader.vector(heap, len, 16, 16)?;
            for _ in 0..len {
                let r = reader.in_real()?;
                let i = reader.in_real()?;
                items.push(crate::object::RComplex { r, i });
            }
            heap.alloc_decoded(RObject::Complex(items))?
        }
        STRSXP => {
            let len = read_length(reader)?;
            let mut items = reader.vector(heap, len, 4, 8)?;
            for _ in 0..len {
                match read_item(heap, interner, reader, default_env, prim_lookup)? {
                    Item::Char(text) => items.push(text),
                    Item::Object(_) => return None,
                }
            }
            heap.alloc_decoded(RObject::String(items))?
        }
        VECSXP | EXPRSXP => {
            let len = read_length(reader)?;
            let mut items = reader.vector(heap, len, 4, 8)?;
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
            heap.alloc_decoded(body)?
        }
        RAWSXP => {
            let len = read_length(reader)?;
            let mut items = reader.vector(heap, len, 1, 1)?;
            match reader.format {
                WireFormat::Ascii | WireFormat::AsciiHex => {
                    for _ in 0..len {
                        let word = reader.in_word()?;
                        let value = u32::from_str_radix(word, 16).ok()?;
                        if value > 255 {
                            return None;
                        }
                        items.push(value as u8);
                    }
                }
                WireFormat::Binary | WireFormat::Xdr => {
                    items.resize(len, 0);
                    reader.read_into(&mut items)?;
                }
            }
            heap.alloc_decoded(RObject::Raw(items))?
        }
        S4SXP => heap.alloc_decoded(RObject::S4Object)?,
        BCODESXP => read_bytecode(heap, interner, reader, default_env, prim_lookup)?,
        ALTREP_SXP => altrep::read(heap, interner, reader, default_env, prim_lookup)?,
        _ => return None,
    };
    reader.pending_bytes = enclosing_bytes;
    // Only newly decoded objects reach this point. References and
    // session-owned objects must not acquire flags from the input.
    if hasattr && type_num != ALTREP_SXP {
        let attrib = read_attrib(heap, interner, reader, default_env, prim_lookup)?;
        heap.get_mut(id)?.attrib = attrib;
    }
    heap.get_mut(id)?.flags.s4 = levs & S4_OBJECT_LEVS != 0;
    Some(Item::Object(id))
}

/// The iterative chain reader exactly as GNU's ReadItem_Iterative
/// arranges: pairlist-family nodes build in a loop — attributes first,
/// then the tag slot, then the car — the chain closing on the first
/// non-pairlist tail.
fn read_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    mut flags: u32,
) -> Option<ValueId> {
    let mut first: Option<ValueId> = None;
    let mut last: Option<ValueId> = None;
    loop {
        let (type_num, levs, _, hasattr, hastag) = unpack_flags(flags);
        // Allocate the chain node with its final type — closure and
        // promise field semantics differ from pairlist nodes exactly as
        // GNU's shared cons layout arranges.
        heap.check_decode_node()?;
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
        let slot = heap.get_mut(id)?;
        slot.attrib = attrib;
        slot.flags.s4 = levs & S4_OBJECT_LEVS != 0;
        slot.flags.dots = type_num == DOTSXP;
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
        let next_type = next_flags & 255;
        if matches!(next_type, LISTSXP | LANGSXP | CLOSXP | PROMSXP | DOTSXP) {
            flags = next_flags;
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
                // Public fetch hooks can return arbitrary pre-existing R
                // graphs. Validate only actual wire bytecode while reading,
                // before its promise or closure can execute.
                if matches!(reader.persistent_resolver, Some(PersistentRestore::Hook(_)))
                    && !matches!(
                        words.first().copied(),
                        Some(GNU_BC_MIN_VERSION..=GNU_BC_VERSION)
                    )
                {
                    return None;
                }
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
                values.push(heap.alloc_decoded(RObject::Bytecode(std::rc::Rc::new(chunk)))?);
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
                if kind == BCREPREF {
                    values.push(*refs.get(&reader.in_int()?)?);
                    continue;
                }
                let mut index = None;
                if kind == BCREPDEF {
                    let slot = reader.in_int()?;
                    if usize::try_from(slot).ok()? >= ref_count || refs.contains_key(&slot) {
                        return None;
                    }
                    index = Some(slot);
                    kind = reader.in_int()? as u32;
                }
                if matches!(kind, LANGSXP | LISTSXP | ATTRLANGSXP | ATTRLISTSXP) {
                    let attrib = if matches!(kind, ATTRLANGSXP | ATTRLISTSXP) {
                        read_attrib(heap, interner, reader, default_env, prim_lookup)?
                    } else {
                        ValueId::NIL
                    };
                    let tag = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
                    let node = if matches!(kind, LANGSXP | ATTRLANGSXP) {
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
                    let node = heap.alloc_decoded(node)?;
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
    // Keep GNU's source expression (constant zero) for body() and as the
    // evaluator fallback for instructions outside the supported subset.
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

/// Read a persistent/namespace string vector exactly as GNU's InStringVec —
/// the zero placeholder, element count, then character items.
fn read_string_vec_items(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<Vec<InternedStr>> {
    if reader.in_int()? != 0 {
        return None;
    }
    let len = reader.in_int()?;
    if len < 1 {
        return None;
    }
    let enclosing_bytes = reader.pending_bytes;
    let mut values = reader.vector(heap, len as usize, 4, 8)?;
    for _ in 0..len {
        match read_item(heap, interner, reader, default_env, prim_lookup)? {
            Item::Char(text) => values.push(text),
            Item::Object(_) => return None,
        }
    }
    reader.pending_bytes = enclosing_bytes;
    Some(values)
}

/// The namespace/package string vector answers its first element — the name
/// the registry lookup resolves exactly as GNU's R_FindNamespace1 arrangement.
fn read_string_vec(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<String> {
    read_string_vec_items(heap, interner, reader, default_env, prim_lookup)?
        .into_iter()
        .next()
        .map(|id| interner.string_text(id).to_owned())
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
    decode_rds_with_persistent_resolver(heap, interner, bytes, default_env, prim_lookup, None)
}

/// Decode one GNU stream with the persistent-restore hook lazyload uses.
pub fn decode_rds_with_persistent_resolver(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<&PersistentResolver<'_>>,
) -> Option<(ValueId, usize)> {
    decode_rds_with_restore(
        heap,
        interner,
        bytes,
        default_env,
        prim_lookup,
        persistent_resolver.map(PersistentRestore::Lookup),
    )
}

/// Decode using either a package resolver or an evaluating restore hook.
pub fn decode_rds_with_restore(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<PersistentRestore<'_>>,
) -> Option<(ValueId, usize)> {
    let mut input = bytes;
    decode_input(
        heap,
        interner,
        &mut input,
        (bytes.len(), 0),
        default_env,
        prim_lookup,
        persistent_resolver,
    )
}

/// Decode a replayable GNU stream. The decoder factory must read the same
/// immutable record on each call. Validate the entire codec stream before
/// invoking any restore hook: a corrupt footer must not publish identities.
/// Only the verified byte count may authorize vector reservations.
///
/// I/O errors describe bad compression or a length mismatch. An invalid
/// serialization or a denied allocation returns Ok(None) as in decode_rds.
pub fn decode_rds_stream<R: std::io::Read>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    open: impl Fn() -> R,
    expected: Option<usize>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<&PersistentResolver<'_>>,
) -> std::io::Result<Option<(ValueId, usize)>> {
    decode_rds_stream_with_restore(
        heap,
        interner,
        open,
        expected,
        default_env,
        prim_lookup,
        persistent_resolver.map(PersistentRestore::Lookup),
    )
}

/// Decode using either a package resolver or an evaluating restore hook.
pub fn decode_rds_stream_with_restore<R: std::io::Read>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    open: impl Fn() -> R,
    expected: Option<usize>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<PersistentRestore<'_>>,
) -> std::io::Result<Option<(ValueId, usize)>> {
    use std::io::{BufRead, BufReader, ErrorKind};
    let capacity = expected.unwrap_or(8192).clamp(1, 8192);
    if heap.check_allocation(capacity, 1).is_err() {
        return Ok(None);
    }
    let mut input = BufReader::with_capacity(capacity, open());
    let mut length = 0usize;
    loop {
        if heap.check_numerical_limits().is_err() {
            return Ok(None);
        }
        let n = input.fill_buf()?.len();
        if n == 0 {
            break;
        }
        length = length.checked_add(n).ok_or(ErrorKind::InvalidData)?;
        if expected.is_some_and(|size| length > size) {
            return Err(ErrorKind::InvalidData.into());
        }
        input.consume(n);
    }
    if expected.is_some_and(|size| length != size) {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    // Release the first codec's dictionary before opening the second.
    drop(input);
    let mut input = BufReader::with_capacity(capacity, open());
    Ok(decode_input(
        heap,
        interner,
        &mut input,
        (length, capacity),
        default_env,
        prim_lookup,
        persistent_resolver,
    ))
}

fn decode_input(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    input: &mut dyn std::io::BufRead,
    (len, pending_bytes): (usize, usize),
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<PersistentRestore<'_>>,
) -> Option<(ValueId, usize)> {
    let mut reader = Reader {
        input,
        len,
        pending_bytes,
        pos: 0,
        word: [0; 128],
        format: WireFormat::Xdr,
        refs: Vec::new(),
        persistent_resolver,
        string_expansion_remaining: heap.limits.memory_cap_bytes.map_or(1 << 20, |cap| {
            (cap.saturating_sub(heap.payload_bytes())
                .saturating_sub(pending_bytes)
                / 64)
                .min(1 << 20)
        }),
    };
    reader.format = match reader.fixed::<2>()? {
        [b'A', _] => WireFormat::Ascii,
        [b'B', _] => WireFormat::Binary,
        [b'X', _] => WireFormat::Xdr,
        [b'\n', b'A'] => {
            // A trailing newline from a previous ASCII object.
            reader.in_char()?;
            WireFormat::Ascii
        }
        _ => return None,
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
    fn streamed_rds_crosses_refills_and_reports_logical_consumption() {
        struct ShortReads<'a>(&'a [u8]);
        impl std::io::Read for ShortReads<'_> {
            fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
                let n = dst.len().min(3);
                std::io::Read::read(&mut self.0, &mut dst[..n])
            }
        }
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let text = names.intern_string(&"ab\t\\\u{0001}\n".repeat(2400));
        let chars = heap.alloc(RObject::String(vec![text]));
        let raw = heap.alloc(RObject::Raw(vec![0xa5; 18_123]));
        let reals = heap.alloc(RObject::Real(vec![1.25, -8.625, f64::INFINITY]));
        let values = heap.alloc(RObject::List(vec![chars, raw, reals]));
        for format in [
            WireFormat::Xdr,
            WireFormat::Binary,
            WireFormat::Ascii,
            WireFormat::AsciiHex,
        ] {
            let mut bytes = encode_rds(&heap, &names, values, format, 3, &|_| None);
            let expected = bytes.clone();
            bytes.extend_from_slice(b"next");
            let (_, consumed) =
                decode_rds(&mut heap, &mut names, &bytes, ValueId::NIL, &|_| None).unwrap();
            let (out, n) = decode_rds_stream(
                &mut heap,
                &mut names,
                || ShortReads(&bytes),
                Some(bytes.len()),
                ValueId::NIL,
                &|_| None,
                None,
            )
            .unwrap()
            .unwrap();
            assert_eq!(n, consumed);
            assert_eq!(
                encode_rds(&heap, &names, out, format, 3, &|_| None),
                expected
            );
        }
    }

    #[test]
    fn stream_checks_the_real_extent_and_pending_containers_before_reserving() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let payload = heap.alloc(RObject::Raw(vec![42; 20_000]));
        let root = heap.alloc(RObject::List(vec![payload]));
        let bytes = encode_rds(&heap, &names, root, WireFormat::Xdr, 3, &|_| None);
        let before = heap.payload_bytes();
        let decode = |heap: &mut Heap, names: &mut SymbolInterner, data: &[u8], size| {
            decode_rds_stream(heap, names, || data, size, ValueId::NIL, &|_| None, None)
        };
        assert!(decode(&mut heap, &mut names, &bytes, Some(usize::MAX)).is_err());
        assert!(decode(&mut heap, &mut names, &bytes, Some(bytes.len() - 1)).is_err());
        assert!(
            decode(&mut heap, &mut names, &bytes[..bytes.len() - 1], None)
                .unwrap()
                .is_none()
        );
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = Some(before + 8192 + 20_000 + 7);
        assert!(
            decode(&mut heap, &mut names, &bytes, None)
                .unwrap()
                .is_none()
        );
        assert_eq!(heap.payload_bytes(), before);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = Some(before + 8192 + 20_000 + 8);
        let (_, consumed) = decode(&mut heap, &mut names, &bytes, None)
            .unwrap()
            .unwrap();
        assert_eq!(consumed, bytes.len());
        assert_eq!(heap.payload_bytes(), before + 20_000 + 8);
    }

    #[test]
    fn persistent_environment_hook_round_trips_identity() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let source_env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let pair = heap.alloc(RObject::List(vec![source_env, source_env]));
        let namer = |value: ValueId| {
            (value == source_env).then(|| vec!["env".to_string(), "1".to_string()])
        };
        let bytes = encode_rds_with_persistent_namer(
            &heap,
            &interner,
            pair,
            WireFormat::Xdr,
            3,
            &|_| None,
            Some(&namer),
        );
        // Two occurrences cross as two PERSISTSXP items exactly as GNU's
        // hook-before-reference-check order arranges; the restore hook is
        // responsible for identity unification.
        assert_eq!(
            bytes
                .windows(4)
                .filter(|w| *w == PERSISTSXP.to_be_bytes())
                .count(),
            2
        );

        let mut decode_heap = Heap::new();
        let placeholder = crate::env::new_environment(&mut decode_heap, ValueId::EMPTY_ENV);
        let resolver = |names: &[String]| (names == ["env", "1"]).then_some(placeholder);
        let (decoded, _) = decode_rds_with_persistent_resolver(
            &mut decode_heap,
            &mut interner,
            &bytes,
            ValueId::EMPTY_ENV,
            &|_| None,
            Some(&resolver),
        )
        .expect("persistent stream decodes");
        let Some(RObject::List(items)) = decode_heap.object(decoded) else {
            panic!("persistent round trip root is a list");
        };
        assert_eq!(items.as_slice(), &[placeholder, placeholder]);
    }

    #[test]
    fn external_pointer_and_weakref_shells_cross_the_wire() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let tag = heap.alloc(RObject::String(vec![interner.intern_string("tag")]));
        let protected = heap.alloc(RObject::Integer(vec![7]));
        let pointer = heap.alloc(RObject::External(std::rc::Rc::new(ExternalPointer {
            protected,
            tag,
        })));
        let weakref = heap.alloc(RObject::WeakRef {
            key: tag,
            value: protected,
            finalizer: ValueId::NIL,
            on_exit: true,
        });
        let root = heap.alloc(RObject::List(vec![pointer, pointer, weakref, weakref]));
        let bytes = encode_rds(&heap, &interner, root, WireFormat::Xdr, 3, &|_| None);
        let mut decode_heap = Heap::new();
        let mut decode_interner = SymbolInterner::new();
        let (decoded, _) = decode_rds(
            &mut decode_heap,
            &mut decode_interner,
            &bytes,
            ValueId::EMPTY_ENV,
            &|_| None,
        )
        .expect("reference-object stream decodes");
        let Some(RObject::List(items)) = decode_heap.object(decoded).cloned() else {
            panic!("reference-object round trip root is a list");
        };
        assert_eq!(
            items[0], items[1],
            "external pointers use the reference lattice"
        );
        assert_eq!(
            items[2], items[3],
            "weak references use the reference lattice"
        );
        let Some(RObject::External(payload)) = decode_heap.object(items[0]) else {
            panic!("first item is an external pointer");
        };
        let pointer = payload
            .downcast_ref::<ExternalPointer>()
            .expect("external payload");
        assert!(
            matches!(decode_heap.object(pointer.protected), Some(RObject::Integer(v)) if v == &vec![7])
        );
        assert!(
            matches!(decode_heap.object(items[2]), Some(RObject::WeakRef { key, .. }) if *key == ValueId::NIL)
        );
    }

    #[test]
    fn gnu_compiled_closure_round_trip_is_byte_exact() {
        let bytes = include_bytes!(
            "../../r-runtime/tests/fixtures/gnu-bytecode-calls/identity-promise.rds"
        );
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let (decoded, consumed) = decode_rds(
            &mut heap,
            &mut interner,
            bytes,
            ValueId::GLOBAL_ENV,
            &|_| None,
        )
        .expect("GNU compiled closure decodes");
        assert_eq!(consumed, bytes.len());
        let encoded = encode_rds(&heap, &interner, decoded, WireFormat::Xdr, 2, &|_| None);
        assert_eq!(encoded, bytes);
    }

    #[test]
    fn plain_xdr_vectors_match_the_pinned_gnu_bytes_exactly() {
        fn bytes(hex: &str) -> Vec<u8> {
            (0..hex.len())
                .step_by(2)
                .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).expect("hex byte"))
                .collect()
        }
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let real = heap.alloc(RObject::Real(vec![1.0, 2.0, 3.0]));
        assert_eq!(
            encode_rds(&heap, &interner, real, WireFormat::Xdr, 3, &|_| None),
            bytes(concat!(
                "580a000000030004070000030500000000055554462d38",
                "0000000e000000033ff000000000000040000000000000004008000000000000"
            )),
            "GNU serialize(c(1,2,3), NULL, version=3)"
        );
        let integer = heap.alloc(RObject::Integer(vec![42]));
        assert_eq!(
            encode_rds(&heap, &interner, integer, WireFormat::Xdr, 3, &|_| None),
            bytes(concat!(
                "580a000000030004070000030500000000055554462d38",
                "0000000d000000010000002a"
            )),
            "GNU serialize(42L, NULL, version=3)"
        );
    }

    #[test]
    fn decoding_stops_at_the_node_cap_even_when_finishing_parent_lists() {
        let mut source = Heap::new();
        let mut strings = SymbolInterner::new();
        let mut list = ValueId::NIL;
        let mut chain = ValueId::NIL;
        for _ in 0..32 {
            list = source.alloc(RObject::List(vec![list]));
            chain = source.alloc(RObject::Pairlist {
                car: ValueId::NIL,
                cdr: chain,
                tag: ValueId::NIL,
            });
        }
        for root in [list, chain] {
            let bytes = encode_rds(&source, &strings, root, WireFormat::Xdr, 3, &|_| None);
            let mut heap = Heap::new();
            let cap = heap.live_count() + 8;
            heap.limits.node_cap = Some(cap);
            assert!(decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).is_none());
            assert_eq!(heap.live_count(), cap);
            assert!(!heap.limits.node_cap_tripped);
            heap.limits.node_cap = Some(cap + 32);
            let (_, consumed) =
                decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).unwrap();
            assert_eq!(consumed, bytes.len());
        }
    }

    #[test]
    fn nested_vector_capacity_includes_unpublished_parent_and_allows_retry() {
        let mut heap = Heap::new();
        let mut strings = SymbolInterner::new();
        let child = heap.alloc(RObject::Integer(vec![42]));
        let parent = heap.alloc(RObject::List(vec![child]));
        for format in [WireFormat::Xdr, WireFormat::Binary, WireFormat::Ascii] {
            let bytes = encode_rds(&heap, &strings, parent, format, 3, &|_| None);
            let before = heap.payload_bytes();
            heap.limits.memory_cap_bytes = Some(before + 11);
            assert!(decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).is_none());
            assert_eq!(heap.payload_bytes(), before);
            assert!(!heap.limits.memory_cap_tripped);
            heap.limits.memory_cap_bytes = Some(before + 12);
            let (_, consumed) =
                decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).unwrap();
            assert_eq!(consumed, bytes.len());
            assert_eq!(heap.payload_bytes(), before + 12);
        }
    }

    #[test]
    fn truncated_wire_lengths_are_rejected_before_reservation() {
        let mut heap = Heap::new();
        let mut strings = SymbolInterner::new();
        for input in [
            "A\n2\n263936\n197888\n9\n2147483647\na",
            "A\n2\n263936\n197888\n249\n0\n2147483647\n",
            "A\n2\n263936\n197888\n15\n2147483647\n",
        ] {
            assert!(
                decode_rds(
                    &mut heap,
                    &mut strings,
                    input.as_bytes(),
                    ValueId::NIL,
                    &|_| None
                )
                .is_none()
            );
            assert_eq!(heap.live_count(), 0);
        }
    }

    #[test]
    fn version_three_preserves_compact_integer_identity_and_symbol_indexes() {
        let mut heap = Heap::new();
        let mut strings = SymbolInterner::new();
        let mut range = |first, last| {
            heap.alloc_integer_sequence(crate::altrep::CompactSeq::int_range(first, last).unwrap())
                .unwrap()
        };
        let up = range(1, 3);
        let down = range(4, 2);
        let singleton = range(1, 1);
        let pair = heap.alloc(RObject::List(vec![up, down]));
        // GNU serialize(list(1:3,4:2),NULL,ascii=TRUE,version=3).
        let expected: &[u8] = b"A\n3\n263936\n197888\n5\nUTF-8\n19\n2\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n3\n1\n1\n254\n238\n2\n511\n2\n767\n2\n13\n1\n13\n254\n14\n3\n3\n4\n-1\n254\n";
        assert_eq!(
            encode_rds(&heap, &strings, pair, WireFormat::Ascii, 3, &|_| None),
            expected
        );
        let (decoded, consumed) =
            decode_rds(&mut heap, &mut strings, expected, ValueId::NIL, &|_| None).unwrap();
        assert_eq!(consumed, expected.len());
        assert_eq!(
            encode_rds(&heap, &strings, decoded, WireFormat::Ascii, 3, &|_| None),
            expected
        );
        let Some(RObject::List(items)) = heap.object(decoded) else {
            unreachable!()
        };
        let first = items[0];
        assert!(heap.materialize_altrep(first).unwrap());
        assert_eq!(
            encode_rds(&heap, &strings, decoded, WireFormat::Ascii, 3, &|_| None),
            expected
        );
        let dense = heap.alloc(RObject::Integer(vec![1, 2, 3]));
        let binary = |heap: &Heap, id, version| {
            encode_rds(heap, &strings, id, WireFormat::Xdr, version, &|_| None)
        };
        assert_eq!(binary(&heap, up, 2), binary(&heap, dense, 2));
        assert_eq!(binary(&heap, up, 3).len(), 133);
        assert_eq!(binary(&heap, singleton, 3).len(), 35);
        assert_eq!(binary(&heap, dense, 3).len(), 43);
        // Interior edits leave the endpoints and length unchanged. Exercise
        // a stale marker as well as the normal mutable access path below.
        let stale = heap.get_mut(down).unwrap();
        stale.compact_integer_sequence = true;
        let RObject::Integer(values) = &mut stale.body else {
            unreachable!()
        };
        values[1] = i32::MAX;
        let edited = heap.alloc(RObject::Integer(vec![4, i32::MAX, 2]));
        assert_eq!(binary(&heap, down, 3), binary(&heap, edited, 3));
        let Some(RObject::Integer(values)) = heap.object_mut(up) else {
            unreachable!()
        };
        values[2] = 4;
        assert_eq!(binary(&heap, up, 3).len(), 43);
    }

    #[test]
    fn xdr_long_lengths_use_two_32_bit_words() {
        let heap = Heap::new();
        let interner = SymbolInterner::new();
        for (high, low) in [(0u32, 0x8000_0001u32), (1, 7)] {
            let bytes = [u32::MAX, high, low].map(u32::to_be_bytes).concat();
            let length = usize::try_from((u64::from(high) << 32) | u64::from(low)).ok();
            let mut reader = Reader {
                pending_bytes: 0,
                string_expansion_remaining: 0,
                input: &mut bytes.as_slice(),
                len: bytes.len(),
                word: [0; 128],
                pos: 0,
                format: WireFormat::Xdr,
                refs: Vec::new(),
                persistent_resolver: None,
            };
            assert_eq!(read_length(&mut reader), length);
            if let Some(length) = length {
                let mut writer = Writer {
                    version: 3,
                    heap: &heap,
                    interner: &interner,
                    out: Vec::new(),
                    format: WireFormat::Xdr,
                    refs: Default::default(),
                    prim_name: &|_| None,
                    persistent_namer: None,
                };
                writer.write_length(length);
                assert_eq!(writer.out, bytes);
            }
        }
    }
}
