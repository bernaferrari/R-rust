//! GNU serialization wire format — the byte-exact reader and writer for
//! the streams GNU's `serialize`/`unserialize`/`save`/`load` produce,
//! exactly as src/main/serialize.c arranges. Three container formats
//! share one tokenized object grammar: ASCII text (decimal reals in
//! `%.16g`, hexadecimal reals in `%a` for the asciihex variant), XDR
//! binary big-endian, and binary in host byte order. Versions 2 and 3
//! differ in the native-encoding declaration and ALTREP support.
//!
//! Reference semantics exactly as GNU: symbols and environments enter
//! the reference table in order of first encounter — a repeated symbol
//! or environment emits a packed REFSXP index rather than a second full
//! encoding. Character content, vectors and pairlists never dedupe.
//!
//! Version 3 preserves compact integer sequences. Version 2 and other
//! ALTREP providers use dense vectors. The reader also recognizes GNU's
//! typed base wrappers and bounds deferred numeric string expansion per stream.

mod altrep;
pub(crate) mod bytecode;
mod decode;
mod decode_compound;
mod encode;
mod encode_aux;
mod reader;
#[cfg(test)]
mod tests;
mod wire;

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;
use crate::primitive_ids::PrimitiveId;

pub use bytecode::BytecodeIssue;
pub use decode::{
    DecodedFrame, Translation, decode_public, decode_rds, decode_rds_stream,
    decode_rds_stream_with_restore, decode_rds_with_persistent_resolver, decode_rds_with_restore,
};
use decode::{read_attrib, read_item_with_flags, read_object_item};
pub use encode::{encode_public, encode_rds, encode_rds_with_persistent_namer};
use reader::{Item, Reader};
pub use reader::{StreamHeader, stream_header};
pub use wire::{format_g16, format_hex_float, parse_real_token};
use wire::{gnu_typeof_value, unpack_flags};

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

// Byte-code constant-cell administrative types used by GNU's
// WriteBCLang/ReadBCLang grammar.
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
const BINDING_LOCK_LEVS: u32 = 1 << 14;
const ACTIVE_BINDING_LEVS: u32 = 1 << 15;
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

/// Container formats matching GNU's pstream types.
/// AsciiHex reads identically to Ascii — the distinction lives only in
/// the real-number tokens the writer emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WireFormat {
    Ascii,
    AsciiHex,
    Binary,
    Xdr,
}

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

pub type NamespaceRestore<'a> =
    dyn Fn(&mut Heap, &mut SymbolInterner, &str) -> Option<ValueId> + 'a;
pub type RestoreHook<'a> = dyn Fn(&mut Heap, &mut SymbolInterner, ValueId) -> Option<ValueId> + 'a;

/// Package databases resolve placeholder identities without evaluation.
/// A public lazyLoadDBfetch hook receives the actual serialized string
/// vector and runs in the owning session at the point it is encountered.
#[derive(Clone, Copy)]
pub enum PersistentRestore<'a> {
    Lookup(&'a PersistentResolver<'a>),
    Package {
        resolve: &'a PersistentResolver<'a>,
        issue: &'a std::cell::Cell<Option<BytecodeIssue>>,
    },
    Hook(&'a RestoreHook<'a>),
    LazyFetch {
        restore: &'a RestoreHook<'a>,
        namespace: &'a NamespaceRestore<'a>,
        issue: &'a std::cell::Cell<Option<BytecodeIssue>>,
    },
}

fn package_label<'a>(heap: &Heap, interner: &'a SymbolInterner, id: ValueId) -> Option<&'a str> {
    let name = crate::attrib::get_attrib(heap, interner, id, "name")?;
    let RObject::String(names) = heap.object(name)? else {
        return None;
    };
    let name = interner.string_text(*names.first()?);
    name.starts_with("package:").then_some(name)
}

fn attached_package(heap: &Heap, interner: &SymbolInterner, name: &str) -> Option<ValueId> {
    let mut cursor = heap.packages.global_env_id?;
    for _ in 0..heap.live_count() {
        cursor = crate::env::enclosure_of(heap, cursor)?;
        if package_label(heap, interner, cursor) == Some(name) {
            return Some(cursor);
        }
    }
    None
}

pub fn call_reference_hook(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    hook: ValueId,
    object: ValueId,
) -> crate::eval::EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(object);
    roots.protect(hook);
    let global = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    let args = heap
        .alloc_decoded(RObject::Pairlist {
            car: object,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        })
        .ok_or(crate::eval::EvalError::TypeError(
            "arena node limit exceeded",
        ))?;
    let call = heap
        .alloc_decoded(RObject::Language {
            car: hook,
            cdr: args,
            tag: ValueId::NIL,
        })
        .ok_or(crate::eval::EvalError::TypeError(
            "arena node limit exceeded",
        ))?;
    crate::eval::eval(heap, interner, call, global)
}
