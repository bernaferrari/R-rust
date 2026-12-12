//! RBG1 — the flat index-addressed binary graph format, wire-compatible
//! with the canonical encoding the conversion pipeline writes: every object
//! is a node in an index-addressed table, references between objects are
//! u32 node indices, and two-pass materialization handles arbitrary sharing
//! and true cycles by construction. GNU wire compat is intentionally
//! dropped; compat with the baked package assets is the whole point.
//!
//! Layout (all integers little-endian):
//!   magic "RBG1", u32 format_version, u8 compression, u64 uncompressed_len,
//!   u64 compressed_len
//!   payload (compressed when flag set):
//!     u32 node_count   — including the implicit nil node at index 0
//!     node records in index order, starting at index 1
//!
//! Node record: u8 tag, u32 meta, payload. References are u32 node indices;
//! index 0 is the canonical nil object. The root object is index 1 — the
//! writer interns it first.

mod bytecode;

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{InternedStr, SymbolInterner};
use crate::object::{EnvFrame, ExternalPointer, RComplex, RObject};

const MAGIC: &[u8; 4] = b"RBG1";
const FORMAT_VERSION: u32 = 1;
const COMPRESS_NONE: u8 = 0;
const COMPRESS_GZIP: u8 = 1;
const HEADER_LEN: usize = 25;

// Node type tags — identical numbering to the canonical writer.
const T_SYM: u8 = 1;
const T_CHAR: u8 = 2;
const T_LGL: u8 = 3;
const T_INT: u8 = 4;
const T_REAL: u8 = 5;
const T_CPLX: u8 = 6;
const T_STR: u8 = 7;
const T_RAW: u8 = 8;
const T_VEC: u8 = 9;
const T_EXPR: u8 = 10;
const T_LIST: u8 = 11;
const T_LANG: u8 = 12;
const T_CLOS: u8 = 13;
const T_ENV: u8 = 14;
const T_PROM: u8 = 15;
const T_BUILTIN: u8 = 16;
const T_SPECIAL: u8 = 17;
const T_S4: u8 = 18;
const T_BCODE: u8 = 19;
const T_GLOBALENV: u8 = 40;
const T_BASEENV: u8 = 41;
const T_EMPTYENV: u8 = 42;
const T_UNBOUND: u8 = 43;
const T_MISSING: u8 = 44;
const T_BASENAMESPACE: u8 = 45;
const T_NAMESPACE: u8 = 46;
const T_EXTPTR: u8 = 47;
const T_DOTS: u8 = 48;
const T_PERSIST_NS: u8 = 50;

// ---------------------------------------------------------------------------
// Decode
// ---------------------------------------------------------------------------

/// Lazy-database persistent-reference resolution callback. Implementations
/// are deliberately read-only with respect to the heap: environment
/// placeholders are allocated before decoding, so the callback only maps a
/// persistent key to its preallocated object identity.
pub type PersistentResolver<'a> = dyn Fn(&str) -> Option<ValueId> + 'a;

struct Parsed {
    tag: u8,
    meta: u32,
    refs: Vec<u32>,
    data: Vec<u8>,
    len: u32,
}

/// The bundled converter stored each GNU bytecode object as five
/// references: decoded integer words, pool, stack hint, dialect and
/// source. Fold the private containers into the bytecode before slot
/// allocation. A shared vector or another dialect keeps the legacy
/// source-only representation. Never infer a dialect from an opcode.
fn unpack_bytecode(heap: &mut Heap, nodes: &mut [Parsed]) -> Option<()> {
    if !nodes.iter().any(|node| node.tag == T_BCODE) {
        return Some(());
    }
    let Ok(_uses_charge) = heap.reserve_workspace(nodes.len()) else {
        return Some(());
    };
    let mut uses = vec![0u8; nodes.len()];
    uses[1] = 1; // the root is also externally referenced
    for node in nodes.iter() {
        for &reference in &node.refs {
            let count = uses.get_mut(reference as usize)?;
            *count = count.saturating_add(1);
        }
    }
    // Validate the entire record before moving any buffers. A nested
    // source-only wrapper cannot appear in a retained GNU constant pool.
    for node in nodes.iter() {
        if node.tag != T_BCODE {
            continue;
        }
        let &[_, words, pool, _, dialect, source] = node.refs.as_slice() else {
            return Some(());
        };
        let (words, pool, dialect) = (words as usize, pool as usize, &nodes[dialect as usize]);
        if dialect.tag != T_INT
            || dialect.data != 0x4752_4e55_i32.to_le_bytes()
            || uses[words] != 1
            || uses[pool] != 1
            || nodes[words].tag != T_INT
            || nodes[pool].tag != T_VEC
            || !nodes[words]
                .data
                .starts_with(&crate::gnuser::GNU_BC_VERSION.to_le_bytes())
            || nodes[pool].refs.get(1) != Some(&source)
            || bytecode::prove(heap, &nodes[words].data, &nodes[pool].refs[1..], nodes).is_none()
        {
            return Some(());
        }
    }
    for index in 1..nodes.len() {
        if nodes[index].tag != T_BCODE {
            continue;
        }
        let attrib = nodes[index].refs[0];
        let words = nodes[index].refs[1] as usize;
        let pool = nodes[index].refs[2] as usize;
        let code = std::mem::take(&mut nodes[words].data);
        let mut constants = std::mem::take(&mut nodes[pool].refs);
        constants[0] = attrib;
        nodes[index].data = code;
        nodes[index].len = nodes[pool].len;
        nodes[index].refs = constants;
        // No other edge points here. These records need no heap slot.
        nodes[words].tag = 0;
        nodes[pool].tag = 0;
    }
    Some(())
}

struct Cursor<'a> {
    payload: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.payload.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        let end = self.pos + 4;
        let slice = self.payload.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    }

    fn i32(&mut self) -> Option<i32> {
        Some(self.u32()? as i32)
    }

    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let end = self.pos.checked_add(n)?;
        let slice = self.payload.get(self.pos..end)?;
        self.pos = end;
        Some(slice.to_vec())
    }
}

fn parse_node(cursor: &mut Cursor<'_>) -> Option<Parsed> {
    let tag = cursor.u8()?;
    let meta = cursor.u32()?;
    let mut refs = Vec::new();
    let mut data = Vec::new();
    let mut len = 0u32;
    match tag {
        T_SYM | T_NAMESPACE | T_BUILTIN | T_SPECIAL => {
            let n = cursor.u32()? as usize;
            if n > (1 << 24) {
                return None;
            }
            data = cursor.bytes(n)?;
        }
        T_CHAR => {
            let n = cursor.i32()?;
            if n >= 0 {
                len = n as u32;
                data = cursor.bytes(n as usize)?;
            } else {
                len = u32::MAX; // NA marker
            }
        }
        T_LGL | T_INT => {
            len = cursor.u32()?;
            if len as usize > (1 << 28) {
                return None;
            }
            refs.push(cursor.u32()?);
            data = cursor.bytes(len as usize * 4)?;
        }
        T_REAL => {
            len = cursor.u32()?;
            if len as usize > (1 << 27) {
                return None;
            }
            refs.push(cursor.u32()?);
            data = cursor.bytes(len as usize * 8)?;
        }
        T_CPLX => {
            len = cursor.u32()?;
            if len as usize > (1 << 26) {
                return None;
            }
            refs.push(cursor.u32()?);
            data = cursor.bytes(len as usize * 16)?;
        }
        T_STR | T_VEC | T_EXPR | T_S4 | T_BCODE => {
            len = cursor.u32()?;
            if len as usize > (1 << 28) {
                return None;
            }
            refs.push(cursor.u32()?); // attrib
            for _ in 0..len {
                refs.push(cursor.u32()?);
            }
        }
        T_RAW => {
            len = cursor.u32()?;
            if len as usize > (1 << 30) {
                return None;
            }
            refs.push(cursor.u32()?);
            data = cursor.bytes(len as usize)?;
        }
        T_PERSIST_NS => {
            // Persistent environment references encode the hook result as
            // a character vector: element count, then length-prefixed
            // UTF-8 elements. The lazy database conversion emits one key.
            let count = cursor.u32()?;
            if count == 0 || count > 16 {
                return None;
            }
            let n = cursor.u32()? as usize;
            if n > (1 << 20) {
                return None;
            }
            data = cursor.bytes(n)?;
            // Consume any additional hook strings even though package
            // conversion never emits them.
            for _ in 1..count {
                let extra = cursor.u32()? as usize;
                if extra > (1 << 20) {
                    return None;
                }
                let _ = cursor.bytes(extra)?;
            }
        }
        T_LIST | T_LANG | T_CLOS | T_PROM | T_DOTS => {
            for _ in 0..4 {
                refs.push(cursor.u32()?);
            }
        }
        T_EXTPTR => {
            for _ in 0..3 {
                refs.push(cursor.u32()?);
            }
        }
        T_ENV => {
            let _ = cursor.u8()?;
            for _ in 0..3 {
                refs.push(cursor.u32()?);
            }
        }
        T_GLOBALENV | T_BASEENV | T_EMPTYENV | T_UNBOUND | T_MISSING | T_BASENAMESPACE => {}
        _ => return None,
    }
    Some(Parsed {
        tag,
        meta,
        refs,
        data,
        len,
    })
}

/// The framing header shared by every frame consumer — magic, format
/// version, compression method, declared lengths and the whole-frame end
/// offset. Parsing validates the fixed fields and the available length
/// only; nothing here trusts the declared payload lengths enough to
/// allocate from them.
struct FrameHeader {
    method: u8,
    plain_len: usize,
    end: usize,
}

impl FrameHeader {
    fn parse(src: &[u8]) -> Option<Self> {
        if src.len() < HEADER_LEN || src[..4] != *MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(src[4..8].try_into().ok()?);
        if version != FORMAT_VERSION {
            return None;
        }
        let method = src[8];
        if method != COMPRESS_NONE && method != COMPRESS_GZIP {
            return None;
        }
        let plain_len64 = u64::from_le_bytes(src[9..17].try_into().ok()?);
        let stored_len64 = u64::from_le_bytes(src[17..25].try_into().ok()?);
        let plain_len = usize::try_from(plain_len64).ok()?;
        let stored_len = usize::try_from(stored_len64).ok()?;
        if plain_len > (1 << 31) {
            return None;
        }
        let end = HEADER_LEN.checked_add(stored_len)?;
        if src.len() < end {
            return None;
        }
        // Uncompressed frames store the payload verbatim — the declared
        // lengths must agree exactly or the header is lying.
        if method == COMPRESS_NONE && plain_len != stored_len {
            return None;
        }
        Some(FrameHeader {
            method,
            plain_len,
            end,
        })
    }
}

/// The length of the first whole frame at the head of `bytes` — header and
/// stored payload together — answering None when the bytes are truncated,
/// malformed or carry foreign magic. Trailing bytes past the first frame
/// are not an error: streams concatenate frames exactly as GNU's
/// serialization stream arranges.
pub fn frame_len(bytes: &[u8]) -> Option<usize> {
    FrameHeader::parse(bytes).map(|h| h.end)
}

/// Decode the framing header, answering the inflated payload. Compression
/// is the container layer's job exactly as the canonical format arranges;
/// gzip frames inflate here since baked containers store frames whole.
/// Inflation streams through a hard cap one past the declared plain length
/// — the declared length sizes nothing by itself, the exact-length check
/// validates the content, and reading the stream to its end validates the
/// gzip CRC exactly as flate2 arranges.
fn decode_frame_payload(bytes: &[u8]) -> Option<std::borrow::Cow<'_, [u8]>> {
    let header = FrameHeader::parse(bytes)?;
    let stored = &bytes[HEADER_LEN..header.end];
    match header.method {
        // Uncompressed payloads borrow straight from the frame — no copy
        // for the common case exactly as the zero-copy reader arranges.
        COMPRESS_NONE => Some(std::borrow::Cow::Borrowed(stored)),
        COMPRESS_GZIP => {
            use std::io::Read;
            let mut decoder =
                flate2::read::GzDecoder::new(stored).take(header.plain_len as u64 + 1);
            let mut out = Vec::with_capacity(header.plain_len.min(1 << 22));
            decoder.read_to_end(&mut out).ok()?;
            if out.len() != header.plain_len {
                return None;
            }
            Some(std::borrow::Cow::Owned(out))
        }
        _ => None,
    }
}

/// Materialize an object graph from RBG1 frame bytes — the single-object
/// RDS shape: root at node index 1, two-pass linking so cyclic structure
/// materializes correctly. `default_env` wires references to the global
/// environment sentinel — exactly the session the decode runs inside.
pub fn decode_rds(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Option<ValueId> {
    decode_rds_with_persistent_resolver(heap, interner, bytes, default_env, None)
}

/// Materialize one framed object graph with lazy-database persistent
/// references resolved by the caller. The resolver is read-only exactly as
/// the payload form arranges: callers preallocate environment placeholders
/// before decoding so reference resolution never reenters the heap.
pub fn decode_rds_with_persistent_resolver(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
    persistent_resolver: Option<&PersistentResolver<'_>>,
) -> Option<ValueId> {
    let payload = decode_frame_payload(bytes)?;
    decode_payload_with_persistent_resolver(
        heap,
        interner,
        &payload,
        default_env,
        persistent_resolver,
    )
}

/// Materialize a payload graph — the framing-stripped form the lazy-load
/// database reader shares.
pub fn decode_payload(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    payload: &[u8],
    default_env: ValueId,
) -> Option<ValueId> {
    decode_payload_with_persistent_resolver(heap, interner, payload, default_env, None)
}

/// Payload decode with a lazy-database persistent-reference resolver. The
/// resolver is intentionally read-only: environment placeholders are
/// allocated before graph decoding, so reference resolution never needs a
/// reentrant heap borrow.
pub fn decode_payload_with_persistent_resolver(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    payload: &[u8],
    default_env: ValueId,
    persistent_resolver: Option<&PersistentResolver<'_>>,
) -> Option<ValueId> {
    decode_graph(
        heap,
        interner,
        payload,
        default_env,
        persistent_resolver,
        None,
    )
}

type NamespaceLoader = fn(&mut Heap, &mut SymbolInterner, &str) -> Option<ValueId>;

/// A trusted package asset may refer to another bundled namespace which
/// has been initialized but is currently dormant. Public decoders do not
/// have a loader and can only reference already loaded namespaces.
pub fn decode_bundled_rds(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
    persistent_resolver: &PersistentResolver<'_>,
    load_namespace: NamespaceLoader,
) -> Option<ValueId> {
    let payload = decode_frame_payload(bytes)?;
    decode_graph(
        heap,
        interner,
        &payload,
        default_env,
        Some(persistent_resolver),
        Some(load_namespace),
    )
}

fn decode_graph(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    payload: &[u8],
    default_env: ValueId,
    persistent_resolver: Option<&PersistentResolver<'_>>,
    load_namespace: Option<NamespaceLoader>,
) -> Option<ValueId> {
    let mut cursor = Cursor { payload, pos: 0 };
    let node_count = cursor.u32()? as usize;
    if node_count == 0 || node_count > (1 << 28) {
        return None;
    }
    // Every record costs at least its tag and meta — a count denser than
    // the remaining bytes admit is a lying header, so nothing reserves
    // against it.
    let remaining = payload.len() - cursor.pos;
    if node_count - 1 > remaining / 5 {
        return None;
    }
    // Pass 1: parse every record.
    let mut nodes: Vec<Parsed> = Vec::with_capacity(node_count);
    nodes.push(Parsed {
        tag: 0,
        meta: 0,
        refs: vec![],
        data: vec![],
        len: 0,
    });
    for _ in 1..node_count {
        nodes.push(parse_node(&mut cursor)?);
    }
    if cursor.pos != payload.len() {
        return None;
    }

    unpack_bytecode(heap, &mut nodes)?;

    // Namespace activation may register deferred methods. Complete it
    // before allocating any partially linked graph objects.
    if let Some(load) = load_namespace {
        for node in nodes.iter().filter(|node| node.tag == T_NAMESPACE) {
            let name = std::str::from_utf8(&node.data).ok()?;
            if !heap.packages.package_registry.contains_key(name) {
                load(heap, interner, name)?;
            }
        }
    }

    // Pass 2a: allocate every object with its final type. CHAR nodes never
    // become heap objects — they are string content, materializing into the
    // side table the string-vector fill consults. Singletons resolve to
    // their sentinels without allocation.
    let mut ids: Vec<ValueId> = vec![ValueId::NIL; node_count];
    let mut chars: Vec<Option<InternedStr>> = vec![None; node_count];
    for (idx, node) in nodes.iter_mut().enumerate().skip(1) {
        ids[idx] = match node.tag {
            0 => continue,
            T_GLOBALENV => heap.packages.global_env_id.unwrap_or(default_env),
            T_BASEENV => heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
            T_BASENAMESPACE => heap.packages.base_namespace_id.unwrap_or(default_env),
            T_BUILTIN | T_SPECIAL => {
                let name = std::str::from_utf8(&node.data).ok()?;
                let id = heap.eval.primitive_lookup?(name)?;
                heap.alloc(RObject::Primitive(id))
            }
            T_EMPTYENV => ValueId::EMPTY_ENV,
            T_UNBOUND => ValueId::UNBOUND,
            T_MISSING => ValueId::MISSING,
            T_CHAR => {
                let interned = if node.len == u32::MAX {
                    // The NA string sentinel — exactly the interned NUL-
                    // prefixed form the rest of the world recognizes.
                    interner.intern_string("\0NA")
                } else {
                    // GNU's gp encoding bits exactly — the low two meta
                    // bits carry the CHARSXP mark the writer observed,
                    // meta zero decoding unmarked content exactly as the
                    // legacy assets assume. Bytes otherwise retain their
                    // raw identity through the byte index rather than
                    // lossy text.
                    match node.meta & 0b11 {
                        1 => interner.intern_bytes_marked(&node.data, crate::intern::EncMark::Utf8),
                        2 => {
                            interner.intern_bytes_marked(&node.data, crate::intern::EncMark::Latin1)
                        }
                        3 => {
                            interner.intern_bytes_marked(&node.data, crate::intern::EncMark::Bytes)
                        }
                        _ => interner
                            .intern_bytes_marked(&node.data, crate::intern::EncMark::Unknown),
                    }
                };
                chars[idx] = Some(interned);
                ValueId::NIL
            }
            T_SYM => {
                let name = String::from_utf8(node.data.clone()).unwrap_or_default();
                let sym = interner.intern_symbol(&name);
                heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
            }
            T_LGL => {
                let mut items = Vec::with_capacity(node.len as usize);
                let (chunks, _) = node.data.as_chunks::<4>();
                for chunk in chunks {
                    items.push(i32::from_le_bytes(*chunk));
                }
                heap.alloc(RObject::Logical(items))
            }
            T_INT => {
                let mut items = Vec::with_capacity(node.len as usize);
                let (chunks, _) = node.data.as_chunks::<4>();
                for chunk in chunks {
                    items.push(i32::from_le_bytes(*chunk));
                }
                heap.alloc(RObject::Integer(items))
            }
            T_REAL => {
                let mut items = Vec::with_capacity(node.len as usize);
                let (chunks, _) = node.data.as_chunks::<8>();
                for chunk in chunks {
                    items.push(f64::from_bits(u64::from_le_bytes(*chunk)));
                }
                heap.alloc(RObject::Real(items))
            }
            T_CPLX => {
                let mut items = Vec::with_capacity(node.len as usize);
                let (chunks, _) = node.data.as_chunks::<16>();
                for chunk in chunks {
                    let r = f64::from_bits(u64::from_le_bytes(chunk[..8].try_into().ok()?));
                    let i = f64::from_bits(u64::from_le_bytes(chunk[8..].try_into().ok()?));
                    items.push(RComplex { r, i });
                }
                heap.alloc(RObject::Complex(items))
            }
            T_STR => {
                let empty = interner.intern_string("");
                heap.alloc(RObject::String(vec![empty; node.len as usize]))
            }
            T_RAW => heap.alloc(RObject::Raw(node.data.clone())),
            T_VEC => heap.alloc(RObject::List(vec![ValueId::NIL; node.len as usize])),
            T_EXPR => heap.alloc(RObject::Expression(vec![ValueId::NIL; node.len as usize])),
            T_BCODE => heap.alloc(RObject::Bytecode(std::rc::Rc::new(
                crate::object::BytecodeChunk {
                    code: std::mem::take(&mut node.data),
                    constants: vec![ValueId::NIL; node.len as usize],
                },
            ))),
            T_LIST | T_DOTS => heap.alloc(RObject::Pairlist {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            T_LANG => heap.alloc(RObject::Language {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            T_CLOS => heap.alloc(RObject::Closure {
                formals: ValueId::NIL,
                body: ValueId::NIL,
                env: default_env,
            }),
            T_ENV => heap.alloc(RObject::Environment {
                frame: EnvFrame::default(),
                enclos: ValueId::EMPTY_ENV,
            }),
            T_S4 => heap.alloc(RObject::S4Object),
            T_EXTPTR => heap.alloc(RObject::External(std::rc::Rc::new(ExternalPointer {
                protected: ValueId::NIL,
                tag: ValueId::NIL,
            }))),
            T_PROM => heap.alloc(RObject::Promise {
                expr: ValueId::NIL,
                env: default_env,
                value: ValueId::NIL,
            }),
            T_NAMESPACE => {
                // Named namespace references resolve through the loaded
                // package registry exactly as the canonical reader resolves
                // them through the namespace loader.
                let name = std::str::from_utf8(&node.data).ok()?;
                heap.packages.package_registry.get(name).copied()?
            }
            T_PERSIST_NS => {
                let key = String::from_utf8(node.data.clone()).unwrap_or_default();
                persistent_resolver.and_then(|resolve| resolve(&key))?
            }
            _ => return None,
        };
    }

    // Pass 2b: link references and fill vector element slots. Attributes
    // attach to the slot edge exactly as the object model arranges — the
    // wire's attrib reference is the head of the attribute pairlist chain.
    for (idx, node) in nodes.iter().enumerate().skip(1) {
        let id = ids[idx];
        if node.meta & (1 << 4) != 0
            && let Some(slot) = heap.get_mut(id)
        {
            slot.flags.s4 = true;
        }
        match node.tag {
            T_LGL | T_INT | T_REAL | T_CPLX | T_RAW => {
                let attrib = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                }
            }
            // Pass 2a already allocated and charged these exact buffers. Fill them
            // in place so linking never changes the storage swept by GC.
            T_STR => {
                let slot = heap.get_mut(id)?;
                slot.attrib = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let RObject::String(items) = &mut slot.body else {
                    return None;
                };
                for (item, &reference) in items.iter_mut().zip(&node.refs[1..]) {
                    *item = chars.get(reference as usize).copied().flatten()?;
                }
            }
            T_VEC | T_EXPR | T_BCODE => {
                let slot = heap.get_mut(id)?;
                slot.attrib = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let items = match &mut slot.body {
                    RObject::List(items) | RObject::Expression(items) => items,
                    RObject::Bytecode(chunk) => &mut std::rc::Rc::get_mut(chunk)?.constants,
                    _ => return None,
                };
                for (item, &reference) in items.iter_mut().zip(&node.refs[1..]) {
                    *item = ids.get(reference as usize).copied().unwrap_or(ValueId::NIL);
                }
            }
            T_EXTPTR => {
                let protected = *ids.get(node.refs[0] as usize)?;
                let tag = *ids.get(node.refs[1] as usize)?;
                let attrib = *ids.get(node.refs[2] as usize)?;
                let slot = heap.get_mut(id)?;
                slot.body = RObject::External(std::rc::Rc::new(ExternalPointer { protected, tag }));
                slot.attrib = attrib;
            }
            T_S4 => {
                let attrib = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                }
            }
            T_LIST | T_DOTS | T_LANG => {
                let car = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let cdr = ids
                    .get(node.refs[1] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let tagv = ids
                    .get(node.refs[2] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let attrib = ids
                    .get(node.refs[3] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                    match &mut slot.body {
                        RObject::Pairlist {
                            car: c,
                            cdr: d,
                            tag: t,
                        }
                        | RObject::Language {
                            car: c,
                            cdr: d,
                            tag: t,
                        } => {
                            *c = car;
                            *d = cdr;
                            *t = tagv;
                        }
                        _ => {}
                    }
                }
            }
            T_CLOS => {
                let env = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(default_env);
                let formals = ids
                    .get(node.refs[1] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let tail = node.refs[2] as usize;
                let mut body = ids.get(tail).copied().unwrap_or(ValueId::NIL);
                if let Some(RObject::Bytecode(chunk)) = heap.object(body)
                    && !chunk.code.is_empty()
                {
                    // The pool may not have been linked yet. Its source
                    // edge is already known from the normalized graph.
                    let source = *ids.get(*nodes[tail].refs.get(1)? as usize)?;
                    heap.register_compiled_body(id, body);
                    body = source;
                }
                let attrib = ids
                    .get(node.refs[3] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                    if let RObject::Closure {
                        formals: f,
                        body: b,
                        env: e,
                    } = &mut slot.body
                    {
                        *f = formals;
                        *b = body;
                        *e = env;
                    }
                }
            }
            T_ENV => {
                // The enclosure links now; the frame reconstructs in pass 2c
                // once every pairlist cell is fully linked, exactly as the
                // canonical reader arranges. The wire order is enclos,
                // frame, attrib.
                let enclos = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(ValueId::EMPTY_ENV);
                let attrib = ids
                    .get(node.refs[2] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                    if let RObject::Environment { enclos: e, .. } = &mut slot.body {
                        *e = enclos;
                    }
                }
            }
            T_PROM => {
                // The wire order mirrors the closure layout: environment,
                // expression, value, attrib. Baked lazy databases force
                // before encoding, so materialized promises carry their
                // already-forced value exactly as the canonical reader's.
                let env = ids
                    .get(node.refs[0] as usize)
                    .copied()
                    .unwrap_or(default_env);
                let expr = ids
                    .get(node.refs[1] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let value = ids
                    .get(node.refs[2] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                let attrib = ids
                    .get(node.refs[3] as usize)
                    .copied()
                    .unwrap_or(ValueId::NIL);
                if let Some(slot) = heap.get_mut(id) {
                    slot.attrib = attrib;
                    if let RObject::Promise {
                        expr: x,
                        env: e,
                        value: v,
                    } = &mut slot.body
                    {
                        *x = expr;
                        *e = env;
                        *v = value;
                    }
                }
            }
            _ => {}
        }
    }

    // Pass 2c: environment frames — walk the wire pairlist chain, inserting
    // each binding into the frame exactly as the canonical reader's
    // defineVar loop reconstructs them.
    for (idx, node) in nodes.iter().enumerate().skip(1) {
        if node.tag != T_ENV {
            continue;
        }
        let id = ids[idx];
        let mut cursor = ids
            .get(node.refs[1] as usize)
            .copied()
            .unwrap_or(ValueId::NIL);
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
            if let Some(slot) = heap.get_mut(id)
                && let RObject::Environment { frame, .. } = &mut slot.body
            {
                frame.insert(sym, car);
            }
            cursor = cdr;
        }
    }

    // Pool entries may reference later records. Register only after linking.
    if heap.checking_constants() {
        for (node, &id) in nodes.iter().zip(&ids) {
            if node.tag == T_BCODE {
                heap.register_pool(id)?;
            }
        }
    }

    // A nil root interned as index 0 produces no records: the object is nil.
    Some(ids.get(1).copied().unwrap_or(ValueId::NIL))
}

/// Decode the save-frame shape — bindings written as a tagged pairlist
/// chain exactly as the writer frames them — answering name+object pairs
/// in frame order.
pub fn decode_save(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Option<Vec<(String, ValueId)>> {
    let root = decode_rds(heap, interner, bytes, default_env)?;
    let mut out = Vec::new();
    let mut cursor = root;
    for _ in 0..(1 << 20) {
        if cursor == ValueId::NIL || cursor.is_sentinel() {
            break;
        }
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            out.push((interner.symbol_name(*name).to_string(), car));
        }
        cursor = cdr;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Encode
// ---------------------------------------------------------------------------

/// Writer index keys — objects, character content, and sentinels share the
/// one index space exactly as the wire arranges. Character nodes key by
/// their interned identity so shared strings dedupe exactly as the
/// canonical format's CHAR sharing does.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Object(ValueId),
    Char(InternedStr),
    Sentinel(u8),
}

struct GraphWriter<'h, 'i> {
    heap: &'h Heap,
    interner: &'i SymbolInterner,
    indices: std::collections::HashMap<Key, u32>,
    order: Vec<Key>,
}

impl<'h, 'i> GraphWriter<'h, 'i> {
    fn new(heap: &'h Heap, interner: &'i SymbolInterner) -> Self {
        GraphWriter {
            heap,
            interner,
            indices: std::collections::HashMap::new(),
            order: Vec::new(),
        }
    }

    fn intern_key(&mut self, key: Key) -> u32 {
        if let Some(idx) = self.indices.get(&key) {
            return *idx;
        }
        let idx = (self.order.len() + 1) as u32;
        self.indices.insert(key, idx);
        self.order.push(key);
        idx
    }

    fn sentinel_tag(value: ValueId) -> Option<u8> {
        if value == ValueId::GLOBAL_ENV {
            Some(T_GLOBALENV)
        } else if value == ValueId::BASE_ENV {
            Some(T_BASEENV)
        } else if value == ValueId::EMPTY_ENV {
            Some(T_EMPTYENV)
        } else if value == ValueId::UNBOUND {
            Some(T_UNBOUND)
        } else if value == ValueId::MISSING {
            Some(T_MISSING)
        } else {
            None
        }
    }

    /// The index key a value maps to — the single mapping intern() and
    /// reference emission share exactly, since a value interned as a
    /// sentinel pseudo-reference must resolve as that same sentinel at
    /// every referencing node. The session's global and base environments
    /// cross as pseudo-references exactly as GNU's globalenv/baseenv
    /// items: the environment graph is session state, never document
    /// content.
    fn key_for(&self, value: ValueId) -> Option<Key> {
        if value == ValueId::NIL {
            return None;
        }
        if let Some(tag) = Self::sentinel_tag(value) {
            return Some(Key::Sentinel(tag));
        }
        if value.is_sentinel() {
            return None;
        }
        if matches!(self.heap.object(value), Some(RObject::Environment { .. })) {
            if self.heap.packages.global_env_id == Some(value) {
                return Some(Key::Sentinel(T_GLOBALENV));
            }
            if self.heap.packages.base_env_id == Some(value) {
                return Some(Key::Sentinel(T_BASEENV));
            }
        }
        Some(Key::Object(value))
    }

    /// Intern an object and every edge it references — breadth-first in
    /// emission order exactly as the canonical writer's cursor walk. The
    /// returned index is stable across the whole document.
    fn intern(&mut self, value: ValueId) -> u32 {
        let Some(key) = self.key_for(value) else {
            return 0;
        };
        if matches!(key, Key::Sentinel(_)) {
            return self.intern_key(key);
        }
        if self.indices.contains_key(&key) {
            return self.intern_key(key);
        }
        let idx = self.intern_key(key);
        // Edges intern eagerly — children must hold indices before the
        // emission pass writes this node's reference slots.
        if let Some(slot) = self.heap.get(value) {
            if slot.attrib != ValueId::NIL {
                self.intern(slot.attrib);
            }
            match &slot.body {
                RObject::String(items) => {
                    for item in items.iter().copied() {
                        self.intern_key(Key::Char(item));
                    }
                }
                RObject::List(items) | RObject::Expression(items) => {
                    for item in items.iter().copied() {
                        self.intern(item);
                    }
                }
                RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
                    self.intern(*car);
                    self.intern(*cdr);
                    self.intern(*tag);
                }
                RObject::Closure { formals, body, env } => {
                    self.intern(*env);
                    self.intern(*formals);
                    self.intern(*body);
                }
                RObject::Promise {
                    expr,
                    env,
                    value: v,
                } => {
                    self.intern(*env);
                    self.intern(*expr);
                    self.intern(*v);
                }
                RObject::External(payload) => {
                    if let Some(pointer) = payload.downcast_ref::<ExternalPointer>() {
                        self.intern(pointer.protected);
                        self.intern(pointer.tag);
                    }
                }
                RObject::Symbol { .. } => {}
                RObject::Environment { .. } => {
                    // Environment encoding is deferred: the new world's
                    // frame is not a heap pairlist, and synthesizing one
                    // mid-encode would mutate the very heap being read.
                    // Package namespaces cross documents by name reference
                    // instead — the T_NAMESPACE path the loader consumes.
                }
                _ => {}
            }
        }
        idx
    }

    fn emit(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&((self.order.len() + 1) as u32).to_le_bytes());
        for key in &self.order {
            self.emit_node(*key, &mut out);
        }
        out
    }

    fn push_meta(&self, out: &mut Vec<u8>) {
        // gp bits and the obj bit are presentation metadata the new world
        // does not maintain — zero exactly as a fresh object's bits read.
        out.extend_from_slice(&0u32.to_le_bytes());
    }

    fn push_ref(&self, out: &mut Vec<u8>, idx: u32) {
        out.extend_from_slice(&idx.to_le_bytes());
    }

    fn emit_node(&self, key: Key, out: &mut Vec<u8>) {
        match key {
            Key::Sentinel(tag) => {
                out.push(tag);
                self.push_meta(out);
            }
            Key::Char(text) => {
                out.push(T_CHAR);
                // GNU's gp encoding bits exactly — the CHARSXP mark rides
                // the low two meta bits, unknown and NA content writing
                // zero exactly as the legacy arrangement. ASCII content
                // never carries marks — the interner already normalized.
                let bits = if self.interner.string_bytes(text) == b"\0NA" {
                    0u32
                } else {
                    match self.interner.enc_mark(text) {
                        crate::intern::EncMark::Utf8 => 1,
                        crate::intern::EncMark::Latin1 => 2,
                        crate::intern::EncMark::Bytes => 3,
                        crate::intern::EncMark::Unknown => 0,
                    }
                };
                out.extend_from_slice(&bits.to_le_bytes());
                let bytes = self.interner.string_bytes(text);
                if bytes == b"\0NA" {
                    // The NA string marker — negative length exactly as the
                    // canonical writer emits.
                    out.extend_from_slice(&(-1i32).to_le_bytes());
                } else {
                    out.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
                    out.extend_from_slice(bytes);
                }
            }
            Key::Object(value) => {
                let Some(slot) = self.heap.get(value) else {
                    return;
                };
                let attrib_idx = self.object_index(slot.attrib);
                let meta = if slot.flags.s4 { 1u32 << 4 } else { 0 };
                // ALTREP encoding is a read-through-provider operation: the
                // writer has only &Heap, so expansion cannot happen in place.
                // Read the provider into a local dense vector and emit exactly
                // that honest representation; invalid providers fall through
                // to the unrepresentable-object shape below rather than
                // corrupting the document.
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
                match body {
                    RObject::Nil => {
                        // Nil beyond the canonical index-0 — unreachable in
                        // practice; encode as the nil reference directly.
                        out.push(T_LIST);
                        out.extend_from_slice(&meta.to_le_bytes());
                        for _ in 0..4 {
                            self.push_ref(out, 0);
                        }
                    }
                    RObject::Symbol { name, .. } => {
                        out.push(T_SYM);
                        out.extend_from_slice(&meta.to_le_bytes());
                        let text = self.interner.symbol_name(*name);
                        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
                        out.extend_from_slice(text.as_bytes());
                    }
                    RObject::Logical(items) => {
                        out.push(T_LGL);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            out.extend_from_slice(&item.to_le_bytes());
                        }
                    }
                    RObject::Integer(items) => {
                        out.push(T_INT);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            out.extend_from_slice(&item.to_le_bytes());
                        }
                    }
                    RObject::Real(items) => {
                        out.push(T_REAL);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            out.extend_from_slice(&item.to_bits().to_le_bytes());
                        }
                    }
                    RObject::Complex(items) => {
                        out.push(T_CPLX);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            out.extend_from_slice(&item.r.to_bits().to_le_bytes());
                            out.extend_from_slice(&item.i.to_bits().to_le_bytes());
                        }
                    }
                    RObject::String(items) => {
                        out.push(T_STR);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            let idx = self.indices.get(&Key::Char(*item)).copied().unwrap_or(0);
                            self.push_ref(out, idx);
                        }
                    }
                    RObject::Raw(items) => {
                        out.push(T_RAW);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        out.extend_from_slice(items);
                    }
                    RObject::List(items) | RObject::Expression(items) => {
                        let is_expr = matches!(body, RObject::Expression(_));
                        out.push(if is_expr { T_EXPR } else { T_VEC });
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                        self.push_ref(out, attrib_idx);
                        for item in items {
                            let idx = self.object_index(*item);
                            self.push_ref(out, idx);
                        }
                    }
                    RObject::Pairlist { car, cdr, tag } => {
                        out.push(T_LIST);
                        out.extend_from_slice(&meta.to_le_bytes());
                        self.push_ref(out, self.object_index(*car));
                        self.push_ref(out, self.object_index(*cdr));
                        self.push_ref(out, self.object_index(*tag));
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::Language { car, cdr, tag } => {
                        out.push(T_LANG);
                        out.extend_from_slice(&meta.to_le_bytes());
                        self.push_ref(out, self.object_index(*car));
                        self.push_ref(out, self.object_index(*cdr));
                        self.push_ref(out, self.object_index(*tag));
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::Closure { formals, body, env } => {
                        out.push(T_CLOS);
                        out.extend_from_slice(&meta.to_le_bytes());
                        self.push_ref(out, self.object_index(*env));
                        self.push_ref(out, self.object_index(*formals));
                        self.push_ref(out, self.object_index(*body));
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::Promise {
                        expr,
                        env,
                        value: v,
                    } => {
                        out.push(T_PROM);
                        out.extend_from_slice(&meta.to_le_bytes());
                        self.push_ref(out, self.object_index(*env));
                        self.push_ref(out, self.object_index(*expr));
                        self.push_ref(out, self.object_index(*v));
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::External(payload) => {
                        let pointer = payload
                            .downcast_ref::<ExternalPointer>()
                            .copied()
                            .unwrap_or(ExternalPointer {
                                protected: ValueId::NIL,
                                tag: ValueId::NIL,
                            });
                        out.push(T_EXTPTR);
                        out.extend_from_slice(&meta.to_le_bytes());
                        self.push_ref(out, self.object_index(pointer.protected));
                        self.push_ref(out, self.object_index(pointer.tag));
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::S4Object => {
                        out.push(T_S4);
                        out.extend_from_slice(&meta.to_le_bytes());
                        out.extend_from_slice(&0u32.to_le_bytes());
                        self.push_ref(out, attrib_idx);
                    }
                    RObject::Environment { .. } => {
                        if let Some(package) = self
                            .heap
                            .packages
                            .package_registry
                            .iter()
                            .find_map(|(name, env)| (*env == value).then(|| name.clone()))
                        {
                            // Package namespaces are session identities.
                            // They cross the document by name exactly as
                            // GNU's namespace-reference mechanism arranges,
                            // so a decoded closure lands in the very same
                            // namespace environment rather than a hollow copy.
                            out.push(T_NAMESPACE);
                            out.extend_from_slice(&meta.to_le_bytes());
                            out.extend_from_slice(&(package.len() as u32).to_le_bytes());
                            out.extend_from_slice(package.as_bytes());
                        } else {
                            out.push(T_LIST);
                            out.extend_from_slice(&meta.to_le_bytes());
                            for _ in 0..4 {
                                self.push_ref(out, 0);
                            }
                        }
                    }
                    _ => {
                        // Environments, bytecode, altrep, external pointers
                        // and weak references have no new-world encoding yet
                        // — the document degrades to a nil reference rather
                        // than corrupting the graph, exactly as the canonical
                        // writer treats unrepresentable objects.
                        out.push(T_LIST);
                        out.extend_from_slice(&meta.to_le_bytes());
                        for _ in 0..4 {
                            self.push_ref(out, 0);
                        }
                    }
                }
            }
        }
    }

    fn object_index(&self, value: ValueId) -> u32 {
        let Some(key) = self.key_for(value) else {
            return 0;
        };
        self.indices.get(&key).copied().unwrap_or(0)
    }
}

fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.push(COMPRESS_NONE);
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Encode one object graph — the single-object RDS shape exactly as the
/// canonical writer frames it: root interned first, flat node table,
/// uncompressed container since compression is the container layer's job.
pub fn encode_rds(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<u8> {
    let mut writer = GraphWriter::new(heap, interner);
    writer.intern(value);
    let payload = writer.emit();
    encode_frame(&payload)
}

/// Encode a save frame — the bindings assembled as a real tagged pairlist
/// chain in the heap, then encoded as the document root exactly as
/// decode_save's walk expects. The chain nodes are ordinary heap objects:
/// no synthetic records, no parallel index spaces — the graph the writer
/// encodes is the graph the heap contains.
pub fn encode_save(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bindings: &[(String, ValueId)],
) -> Vec<u8> {
    // Build the chain in reverse so the document reads in binding order.
    let mut chain = ValueId::NIL;
    for (name, value) in bindings.iter().rev() {
        let sym = interner.intern_symbol(name);
        let tag = heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        chain = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: chain,
            tag,
        });
    }
    encode_rds(heap, interner, chain)
}

/// Legacy-asset metadata audit exactly as the format migration requires —
/// walks the node records reporting every nonzero T_CHAR meta field, so
/// the encoding-bit arrangement verifies no legacy writer used the low
/// bits for obj/gp flags before they were assigned to encoding marks.
pub fn scan_nonzero_char_meta(bytes: &[u8]) -> Option<Vec<(u32, u32)>> {
    let payload = decode_frame_payload(bytes)?;
    if payload.len() < 4 {
        return None;
    }
    let mut cursor = Cursor {
        payload: &payload,
        pos: 0,
    };
    let node_count = cursor.u32()? as usize;
    if node_count == 0 || node_count > (1 << 28) {
        return None;
    }
    let mut out = Vec::new();
    for idx in 1..node_count {
        let node = parse_node(&mut cursor)?;
        if node.tag == T_CHAR && node.meta != 0 {
            out.push((idx as u32, node.meta));
        }
    }
    Some(out)
}

/// Detail variant of the audit scan — reports the meta value and a hex
/// preview of the content for colliding nodes exactly as the migration
/// analysis requires.
pub fn scan_char_meta_details(bytes: &[u8]) -> Option<Vec<(u32, u32, Vec<u8>)>> {
    let payload = decode_frame_payload(bytes)?;
    if payload.len() < 4 {
        return None;
    }
    let mut cursor = Cursor {
        payload: &payload,
        pos: 0,
    };
    let node_count = cursor.u32()? as usize;
    if node_count == 0 || node_count > (1 << 28) {
        return None;
    }
    let mut out = Vec::new();
    for idx in 1..node_count {
        let node = parse_node(&mut cursor)?;
        if node.tag == T_CHAR && node.meta & 0b11 != 0 {
            out.push((idx as u32, node.meta, node.data.clone()));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare_heap() -> (Heap, SymbolInterner) {
        (Heap::new(), SymbolInterner::new())
    }

    fn frame_for_one() -> (Vec<u8>, Vec<u8>) {
        // A frame encoding integer 1 — small and stable.
        let (mut heap, interner) = bare_heap();
        let value = heap.alloc(RObject::Integer(vec![1]));
        let bytes = encode_rds(&heap, &interner, value);
        let payload = decode_frame_payload(&bytes)
            .expect("self frame decodes")
            .into_owned();
        (bytes, payload)
    }

    #[test]
    fn frame_len_reports_first_frame_with_trailing_bytes() {
        let (bytes, _) = frame_for_one();
        assert_eq!(frame_len(&bytes), Some(bytes.len()));
        // Concatenated stream: the first frame length ignores the second.
        let mut stream = bytes.clone();
        stream.extend_from_slice(&bytes);
        assert_eq!(frame_len(&stream), Some(bytes.len()));
    }

    #[test]
    fn frame_len_rejects_truncated_and_lying_headers() {
        let (bytes, _) = frame_for_one();
        // Truncated header.
        assert_eq!(frame_len(&bytes[..HEADER_LEN - 1]), None);
        // Truncated payload.
        assert_eq!(frame_len(&bytes[..bytes.len() - 1]), None);
        // Foreign magic.
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert_eq!(frame_len(&bad), None);
        // Wrong format version.
        let mut bad = bytes.clone();
        bad[4] = 99;
        assert_eq!(frame_len(&bad), None);
        // Unknown compression method.
        let mut bad = bytes.clone();
        bad[8] = 77;
        assert_eq!(frame_len(&bad), None);
        // Uncompressed frame whose declared lengths disagree.
        let mut bad = bytes.clone();
        let lying = (12345u64).to_le_bytes();
        bad[9..17].copy_from_slice(&lying);
        assert_eq!(frame_len(&bad), None);
        // Declared stored length overflowing the header addition.
        let mut bad = bytes.clone();
        let huge = u64::MAX.to_le_bytes();
        bad[17..25].copy_from_slice(&huge);
        bad[9..17].copy_from_slice(&huge);
        assert_eq!(frame_len(&bad), None);
        // Empty input.
        assert_eq!(frame_len(&[]), None);
    }

    #[test]
    fn linking_keeps_the_admitted_vector_storage_and_sweeps_only_its_charge() {
        let (mut source, mut names) = bare_heap();
        let name = names.intern_string("x");
        let string = source.alloc(RObject::String(vec![name]));
        let expr = source.alloc(RObject::Expression(vec![string]));
        let list = source.alloc(RObject::List(vec![expr, string]));
        let bytes = encode_rds(&source, &names, list);

        let (mut heap, mut names) = bare_heap();
        let keep = heap.alloc(RObject::Raw(vec![0; 64]));
        let baseline = heap.payload_bytes();
        let result = decode_rds(&mut heap, &mut names, &bytes, ValueId::NIL).unwrap();
        let Some(RObject::List(items)) = heap.object(result) else {
            panic!("expected a list");
        };
        assert_eq!(items.capacity(), 2);
        let Some(RObject::Expression(expr)) = heap.object(items[0]) else {
            panic!("expected an expression");
        };
        assert_eq!(expr.capacity(), 1);
        assert_eq!(expr, &[items[1]]);
        let Some(RObject::String(values)) = heap.object(items[1]) else {
            panic!("expected a string");
        };
        assert_eq!(values, &[names.intern_string("x")]);
        assert_eq!(values.capacity(), 1);

        let roots = crate::gc::RootSet {
            stack: &crate::roots::RootStack::new(),
            table: &crate::roots::RootTable::new(),
            extra: &[keep],
        };
        crate::gc::collect(&mut heap, &roots);
        assert_eq!(heap.payload_bytes(), baseline);
    }

    #[test]
    fn invalid_string_reference_cannot_silently_shorten_a_charged_vector() {
        let mut payload = 2u32.to_le_bytes().to_vec();
        payload.push(T_STR);
        for word in [0u32, 1, 0, 1] {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let (mut heap, mut names) = bare_heap();
        let baseline = heap.payload_bytes();
        assert!(decode_payload(&mut heap, &mut names, &payload, ValueId::NIL).is_none());
        let roots = crate::gc::RootSet {
            stack: &crate::roots::RootStack::new(),
            table: &crate::roots::RootTable::new(),
            extra: &[],
        };
        crate::gc::collect(&mut heap, &roots);
        assert_eq!(heap.payload_bytes(), baseline);
    }

    #[test]
    fn decode_payload_rejects_dense_lying_node_count() {
        // node_count far beyond what the byte budget admits — the reserve
        // guard rejects before allocating against the lie.
        let mut payload = Vec::new();
        payload.extend_from_slice(&1000u32.to_le_bytes());
        assert_eq!(payload.len(), 4);
        let (mut heap, mut interner) = bare_heap();
        assert!(decode_payload(&mut heap, &mut interner, &payload, ValueId::NIL).is_none());
    }

    #[test]
    fn gzip_frame_roundtrips_and_validates() {
        use std::io::Write;
        let (plain_bytes, payload) = frame_for_one();
        // Build a gzip-compressed frame by hand around the same payload.
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&payload).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut frame = Vec::new();
        frame.extend_from_slice(MAGIC);
        frame.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        frame.push(COMPRESS_GZIP);
        frame.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        frame.extend_from_slice(&(compressed.len() as u64).to_le_bytes());
        frame.extend_from_slice(&compressed);
        assert_eq!(frame_len(&frame), Some(frame.len()));
        assert_eq!(
            decode_frame_payload(&frame).as_deref(),
            Some(payload.as_slice())
        );
        // A gzip frame concatenated behind an uncompressed one reads
        // frame-by-frame.
        let mut stream = plain_bytes.clone();
        stream.extend_from_slice(&frame);
        assert_eq!(frame_len(&stream), Some(plain_bytes.len()));
        assert_eq!(frame_len(&stream[plain_bytes.len()..]), Some(frame.len()));
        // Corrupted compressed content fails inflation or the length check.
        let mut bad = frame.clone();
        let n = bad.len();
        bad[n - 5] ^= 0xFF;
        assert!(decode_frame_payload(&bad).is_none());
        // A declared plain length disagreeing with the actual inflation
        // fails the exact-length validation.
        let mut bad = frame.clone();
        let lying = ((payload.len() as u64) + 7).to_le_bytes();
        bad[9..17].copy_from_slice(&lying);
        assert!(decode_frame_payload(&bad).is_none());
    }

    #[test]
    fn concatenated_frames_decode_independently() {
        let (bytes, _) = frame_for_one();
        let (mut heap, mut interner) = bare_heap();
        let first = decode_rds(&mut heap, &mut interner, &bytes, ValueId::NIL)
            .expect("first frame decodes");
        // The same bytes with a second frame appended still decode the
        // first object exactly — the stream reader consumes per frame.
        let mut stream = bytes.clone();
        stream.extend_from_slice(&bytes);
        let again = decode_rds(&mut heap, &mut interner, &stream, ValueId::NIL)
            .expect("concatenated first frame decodes");
        let items = |id: ValueId| match heap.object(id) {
            Some(RObject::Integer(vals)) => Some(vals.clone()),
            _ => None,
        };
        assert_eq!(items(first), items(again));
    }
    #[test]
    fn altrep_compact_sequence_encodes_as_dense_integer_without_heap_mutation() {
        let (mut heap, mut interner) = bare_heap();
        let provider: std::rc::Rc<dyn crate::object::AltrepProvider> = std::rc::Rc::new(
            crate::altrep::CompactSeq::int_range(2, 5).expect("valid test sequence"),
        );
        let value = heap.alloc(RObject::Altrep(provider));
        let bytes = encode_rds(&heap, &interner, value);
        assert!(
            matches!(heap.object(value), Some(RObject::Altrep(_))),
            "encoding is read-only and must not expand the heap object"
        );

        let decoded = decode_rds(&mut heap, &mut interner, &bytes, ValueId::NIL)
            .expect("encoded compact sequence decodes");
        assert!(
            matches!(heap.object(decoded), Some(RObject::Integer(values)) if values == &[2, 3, 4, 5])
        );
    }
}
