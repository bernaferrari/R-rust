//! Item-level decoder and public RDS / stream deserialization entry points.

use super::altrep;
use super::decode_compound::{read_bytecode, read_chain};
use super::reader::{Item, Reader, read_length};
use super::wire::unpack_flags;
use super::{
    ALTREP_SXP, BASEENV_SXP, BASENAMESPACE_SXP, BCODESXP, BUILTINSXP, BYTES_MASK, CHARSXP, CLOSXP,
    CPLXSXP, DOTSXP, EMPTYENV_SXP, ENVSXP, EXPRSXP, EXTPTRSXP, GLOBALENV_SXP, INTSXP, LANGSXP,
    LATIN1_MASK, LGLSXP, LISTSXP, MISSINGARG_SXP, NAMESPACESXP, NILVALUE_SXP, PACKAGESXP,
    PERSISTSXP, PROMSXP, PersistentResolver, PersistentRestore, RAWSXP, REALSXP, REFSXP,
    S4_OBJECT_LEVS, S4SXP, SPECIALSXP, STRSXP, SYMSXP, UNBOUNDVALUE_SXP, UTF8_MASK, VECSXP,
    WEAKREFSXP, WireFormat, attached_package,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::object::{Binding, EnvFrame, ExternalPointer, RComplex, RObject};
use crate::primitive_ids::PrimitiveId;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::rc::Rc;

/// The attribute chain reads as an ordinary item exactly as GNU's
/// ReadAttrib arranges — the pairlist validation GNU enforces is a
/// corrupt-stream concern the heap model already structurally answers.
pub(super) fn read_attrib(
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

pub(super) fn read_object_item(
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

pub(super) fn read_item_with_flags(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    flags: u32,
) -> Option<Item> {
    // A public fetch may target arbitrary bytes. Check before descending
    // again, including nested types reached through an iterative chain.
    if (reader.public || reader.persistent_resolver.is_some())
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
            if reader.public && reader.persistent_resolver.is_none() {
                reader.error = Some("no restore method available".to_owned());
                return None;
            }
            let value = match reader.persistent_resolver? {
                PersistentRestore::Lookup(resolve) | PersistentRestore::Package { resolve, .. } => {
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
                PersistentRestore::Hook(restore) | PersistentRestore::LazyFetch { restore, .. } => {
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
            let id = if type_num == PACKAGESXP {
                attached_package(heap, interner, &name)?
            } else if let Some(id) = heap.packages.package_registry.get(&name).copied() {
                id
            } else if let Some(PersistentRestore::LazyFetch { namespace, .. }) =
                reader.persistent_resolver
            {
                let _parents = heap.reserve_diagnostic(reader.pending_bytes).ok()?;
                namespace(heap, interner, &name)?
            } else {
                return None;
            };
            reader.refs.push(id);
            return Some(Item::Object(id));
        }
        ENVSXP => {
            let locked = reader.in_int()? != 0;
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
            if locked {
                crate::env::lock_environment(heap, id).ok()?;
            }
            return Some(Item::Object(id));
        }
        LISTSXP | LANGSXP | CLOSXP | PROMSXP | DOTSXP => {
            return read_chain(heap, interner, reader, default_env, prim_lookup, flags)
                .map(Item::Object);
        }
        _ => {}
    }
    // Non-chain types follow GNU's ReadItem_Recursive default
    // branch — content first, attributes after.
    let enclosing_bytes = reader.pending_bytes;
    let id = match type_num {
        EXTPTRSXP => {
            // Registration precedes the protected/tag items exactly as GNU,
            // preserving cyclic reference topology. The process address never
            // crosses; the portable payload carries only the two object edges.
            let id = heap.alloc_decoded(RObject::External(Rc::new(ExternalPointer {
                protected: ValueId::NIL,
                tag: ValueId::NIL,
            })))?;
            reader.refs.push(id);
            let protected = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            let tag = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
            if let Some(slot) = heap.get_mut(id) {
                slot.body = RObject::External(Rc::new(ExternalPointer { protected, tag }));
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
            let Some(prim_id) = prim_lookup(&name) else {
                if !reader.public {
                    return None;
                }
                if hasattr {
                    read_attrib(heap, interner, reader, default_env, prim_lookup)?;
                }
                if reader.warnings.len() < heap.warning_limit() {
                    reader
                        .warnings
                        .push(format!("unrecognized internal function name \"{name}\""));
                }
                return Some(Item::Object(ValueId::NIL));
            };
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
                if hasattr {
                    read_attrib(heap, interner, reader, default_env, prim_lookup)?;
                }
                return Some(Item::Char(interner.intern_string("\0NA")));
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
            let interned = if mark == EncMark::Unknown
                && !bytes.is_ascii()
                && let (Some(translate), Some(encoding)) =
                    (reader.translate, reader.encoding.as_deref())
                && let Some(translated) = translate(heap, encoding, &bytes)
            {
                interner.intern_bytes_marked(translated.as_bytes(), EncMark::Utf8)
            } else {
                interner.intern_bytes_marked(&bytes, mark)
            };
            // Before R 2.8 CHARSXP could have an attribute item. Consume it
            // in the same reference table and discard the obsolete link.
            if hasattr {
                read_attrib(heap, interner, reader, default_env, prim_lookup)?;
            }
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
                items.push(RComplex { r, i });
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
    heap.get_mut(id)?.flags.set_s4(levs & S4_OBJECT_LEVS != 0);
    Some(Item::Object(id))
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
        if let Some(flags) = heap.get(cursor).map(|s| s.flags)
            && let Some(RObject::Environment { frame, .. }) = heap.object_mut(env)
        {
            frame.insert_binding(
                sym,
                Binding {
                    omitted: flags.omitted_binding(),
                    value: car,
                    locked: flags.locked_binding(),
                    active: flags.active_binding(),
                },
            );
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
/// format magic, version header, encoding declaration for version 3,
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
pub fn decode_rds_stream<R: Read>(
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
pub fn decode_rds_stream_with_restore<R: Read>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    open: impl Fn() -> R,
    expected: Option<usize>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<PersistentRestore<'_>>,
) -> std::io::Result<Option<(ValueId, usize)>> {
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

pub struct DecodedFrame {
    pub value: ValueId,
    pub consumed: usize,
    pub warnings: Vec<String>,
}

pub type Translation = fn(&Heap, &str, &[u8]) -> Option<String>;

/// The public R API reports version errors, warns about unknown primitive
/// names and rejects top-level promises. Internal lazy-load records can
/// legitimately contain promises and have their own diagnostics.
pub fn decode_public(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut bytes: &[u8],
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    restore: Option<PersistentRestore<'_>>,
    translate: Translation,
) -> Result<DecodedFrame, Option<String>> {
    let len = bytes.len();
    let mut reader = Reader::new(heap, &mut bytes, len, 0, restore);
    reader.public = true;
    reader.translate = Some(translate);
    let header = reader.header().ok_or(None)?;
    let version = header.version;
    if !matches!(version, 2 | 3) {
        let writer = header.writer;
        return Err(Some(match header.minimum {
            None => format!(
                "cannot read unreleased workspace version {version} written by experimental R {writer}"
            ),
            Some(minimum) => format!(
                "cannot read workspace version {version} written by R {writer}; need R {minimum} or newer"
            ),
        }));
    }
    reader.encoding = header.encoding;
    let Some(Item::Object(value)) =
        read_item(heap, interner, &mut reader, default_env, prim_lookup)
    else {
        return Err(reader.error);
    };
    if matches!(heap.object(value), Some(RObject::Promise { .. })) {
        return Err(Some("cannot return a promise (PROMSXP) object".to_owned()));
    }
    Ok(DecodedFrame {
        value,
        consumed: reader.pos,
        warnings: reader.warnings,
    })
}

fn decode_input(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    input: &mut dyn BufRead,
    (len, pending_bytes): (usize, usize),
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    persistent_resolver: Option<PersistentRestore<'_>>,
) -> Option<(ValueId, usize)> {
    let mut reader = Reader::new(heap, input, len, pending_bytes, persistent_resolver);
    if !matches!(reader.header()?.version, 2 | 3) {
        return None;
    }
    let value = match read_item(heap, interner, &mut reader, default_env, prim_lookup)? {
        Item::Object(value) => value,
        Item::Char(_) => return None,
    };
    Some((value, reader.pos))
}
