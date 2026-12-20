//! Reference-tracked object graph serializer for GNU RDS streams.

use super::wire::{Buffer, gnu_primitive_type};
use super::{
    ALTREP_SXP, BASEENV_SXP, BASENAMESPACE_SXP, BCODESXP, CLOSXP, CPLXSXP, DOTSXP, EMPTYENV_SXP,
    EXPRSXP, EXTPTRSXP, GLOBALENV_SXP, HAS_ATTR_BIT, HAS_TAG_BIT, INTSXP, IS_OBJECT_BIT, LANGSXP,
    LGLSXP, LISTSXP, MISSINGARG_SXP, NILVALUE_SXP, PERSISTSXP, PROMSXP, PersistentNamer, RAWSXP,
    REALSXP, REFSXP, S4_OBJECT_BIT, S4SXP, SPECIALSXP, STRSXP, UNBOUNDVALUE_SXP, VECSXP,
    WEAKREFSXP, WireFormat, call_reference_hook, package_label,
};
use crate::altrep::CompactSeq;
use crate::eval::{EvalError, RSignal};
use crate::heap::{Heap, LazyDatabaseBacking};
use crate::id::ValueId;
use crate::intern::{EncMark, SymbolInterner};
use crate::object::{ExternalPointer, RObject, TaggedResource};
use crate::primitive_ids::PrimitiveId;
use std::collections::HashMap;
use std::rc::Rc;

/// Reference keys exactly as GNU's object-identity table arranges — but
/// keyed by symbol identity rather than heap object, since the runtime's
/// symbols are per-object spellings of the one interned name GNU would
/// serialize as a single object.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum RefKey {
    Sym(Rc<str>),
    Object(ValueId),
}

pub(super) struct Writer<'h, 'i> {
    version: u32,
    pub(super) heap: Access<'h, Heap>,
    pub(super) interner: Access<'i, SymbolInterner>,
    pub(super) buffer: Buffer,
    hook: ValueId,
    pub(super) failure: Option<RSignal>,
    refs: HashMap<RefKey, u32>,
    reference_count: u32,
    prim_name: &'i dyn Fn(PrimitiveId) -> Option<String>,
    persistent_namer: Option<&'i PersistentNamer<'i>>,
}

// Lazily loaded packages use immutable database callbacks. Only the public R
// serializer may re-enter the interpreter; no borrowed heap edge or interned
// symbol spelling survives a call to user code.
pub(super) enum Access<'a, T> {
    Shared(&'a T),
    Session(&'a mut T),
}

impl<T> std::ops::Deref for Access<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Shared(t) => t,
            Self::Session(t) => t,
        }
    }
}

impl<'h, 'i> Writer<'h, 'i> {
    /// GNU calls the hook on every eligible encounter, even for objects
    /// already in the reference table. A null key requests normal encoding.
    fn write_persistent(&mut self, object: ValueId) -> Result<bool, RSignal> {
        if self.hook == ValueId::NIL || self.special_hook(object).is_some() {
            return Ok(false);
        }
        match self.heap.object(object) {
            Some(RObject::Environment { .. }) => {
                if self
                    .heap
                    .packages
                    .package_registry
                    .values()
                    .any(|&env| env == object)
                    || package_label(&self.heap, &self.interner, object).is_some()
                {
                    return Ok(false);
                }
            }
            Some(RObject::External(_) | RObject::WeakRef { .. }) => {}
            _ => return Ok(false),
        }
        let (Access::Session(heap), Access::Session(interner)) =
            (&mut self.heap, &mut self.interner)
        else {
            return Ok(false);
        };
        let _output = heap.reserve_diagnostic(self.buffer.out.capacity())?;
        let key = call_reference_hook(heap, interner, self.hook, object)?;
        if key == ValueId::NIL {
            return Ok(false);
        }
        let Some(RObject::String(items)) = heap
            .object(key)
            .filter(|v| matches!(v, RObject::String(s) if !s.is_empty()))
        else {
            return Err(EvalError::TypeError("invalid persistent reference hook result").into());
        };
        // GNU OutStringVec writes a zero names marker. Its optional
        // WARN_ABOUT_NAMES_IN_PERSISTENT_STRINGS is disabled by default.
        let keys = items.clone();
        // PERSISTSXP consumes a slot on every encounter, including
        // repeats. Later ordinary objects must still use wire indexes.
        self.reference_count += 1;
        self.refs
            .insert(RefKey::Object(object), self.reference_count);
        self.buffer.out_int(PERSISTSXP as i32);
        self.buffer.out_int(0);
        self.buffer.write_length(keys.len());
        for key in keys {
            self.write_string_element(key);
        }
        Ok(true)
    }

    // -- reference table matching GNU's HashAdd/HashGet semantics --

    pub(super) fn ref_register(&mut self, key: RefKey) -> u32 {
        if let Some(idx) = self.refs.get(&key) {
            return *idx;
        }
        self.reference_count += 1;
        let idx = self.reference_count;
        self.refs.insert(key, idx);
        idx
    }

    pub(super) fn ref_lookup(&self, key: &RefKey) -> Option<u32> {
        self.refs.get(key).copied()
    }

    pub(super) fn out_ref_index(&mut self, i: u32) {
        if i > (i32::MAX as u32) >> 8 {
            self.buffer.out_int(REFSXP as i32);
            self.buffer.out_int(i as i32);
        } else {
            self.buffer.out_int(((i << 8) | REFSXP) as i32);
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

    /// GNU base ALTREP info is a three-cell pairlist. Its two symbols
    /// share reference indexes with ordinary symbols elsewhere in the graph.
    fn write_sequence(&mut self, sequence: &CompactSeq, kind: u32, attrib: ValueId, flags: u32) {
        self.buffer.out_int((ALTREP_SXP | flags) as i32);
        let class = if kind == REALSXP {
            "compact_realseq"
        } else {
            "compact_intseq"
        };
        for name in [class, "base"] {
            self.buffer.out_int(LISTSXP as i32);
            self.write_symbol_name(name);
        }
        self.buffer.out_int(LISTSXP as i32);
        self.buffer.out_int(INTSXP as i32);
        self.buffer.out_int(1);
        self.buffer.out_int(kind as i32);
        self.buffer.out_int(NILVALUE_SXP as i32);
        self.buffer.out_int(REALSXP as i32);
        self.buffer.out_int(3);
        self.buffer.out_real(sequence.length() as f64);
        self.buffer.out_real(f64::from(sequence.first()));
        self.buffer.out_real(f64::from(sequence.increment()));
        self.write_item(attrib);
    }

    // sysdata and public data have independent databases. The hidden loader
    // uses a database-qualified key to avoid collisions with code bindings.
    // Never write that session-specific key as a GNU namespace member.
    fn database_fetch(&self, args: ValueId) -> Option<(ValueId, &'static str, String)> {
        let scalar = |id| match self.heap.object(id)? {
            RObject::String(v) if v.len() == 1 => Some(self.interner.string_text(v[0])),
            _ => None,
        };
        let RObject::Pairlist { car, cdr, .. } = self.heap.object(args)? else {
            return None;
        };
        let package = *car;
        let RObject::Pairlist { car, cdr, .. } = self.heap.object(*cdr)? else {
            return None;
        };
        if *cdr != ValueId::NIL {
            return None;
        }
        let token = scalar(*car)?;
        let (index, name) = token
            .strip_prefix("\u{1f}gnu-lazydb\u{1f}")?
            .split_once('\u{1f}')?;
        let runtime = self.heap.packages.namespace_runtime.get(scalar(package)?)?;
        let database = runtime.lazy_databases.get(index.parse::<usize>().ok()?)?;
        if database.lazy_entries.get(token)? != database.variables.get(name)? {
            return None;
        }
        let LazyDatabaseBacking::SessionFile(path) = database.backing.as_ref()?;
        let op = if path.ends_with("/data/Rdata.rdb") {
            "::"
        } else {
            ":::"
        };
        Some((package, op, name.to_owned()))
    }

    pub(super) fn write_item(&mut self, value: ValueId) {
        // A temporary compiled body is not reachable from its source
        // closure. Keep it alive across recursive writes and reference
        // hooks, including the next iteration of the CDR loop.
        let mut compiled_roots = None;
        let mut current = value;
        // The chain tail loop exactly as GNU's tailcall arrangement: list
        // and language nodes continue on their CDR, closures on their
        // body — the byte stream is the recursive stream restructured to
        // bound stack depth.
        loop {
            if self.failure.is_some() {
                return;
            }
            if matches!(&self.heap, Access::Session(_))
                && crate::eval::traversal_stack_remaining(&self.heap) == 0
            {
                self.failure = Some(EvalError::NodeStackOverflow.into());
                return;
            }
            if self.hook != ValueId::NIL {
                match self.write_persistent(current) {
                    Ok(true) => return,
                    Ok(false) => {}
                    Err(signal) => {
                        self.failure = Some(signal);
                        return;
                    }
                }
            }
            // Persistent references precede even the special-environment
            // sentinel checks, matching GNU's GetPersistentName call order;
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
                    self.buffer.out_int(PERSISTSXP as i32);
                    self.write_string_vec(&names);
                    return;
                }
            }
            if let Some(code) = self.special_hook(current) {
                self.buffer.out_int(code as i32);
                return;
            }
            // Symbols and environments reference-track before any full
            // encoding, matching GNU's HashGet/HashAdd semantics.
            match self.heap.object(current) {
                Some(RObject::Symbol { name, .. }) => {
                    self.write_sym_item(*name);
                    return;
                }
                Some(RObject::Environment { .. }) => {
                    let key = RefKey::Object(current);
                    if let Some(idx) = self.ref_lookup(&key) {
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
                    if let Some(idx) = self.ref_lookup(&key) {
                        self.out_ref_index(idx);
                        return;
                    }
                    self.ref_register(key);
                }
                Some(RObject::WeakRef { .. }) => {
                    let key = RefKey::Object(current);
                    if let Some(idx) = self.ref_lookup(&key) {
                        self.out_ref_index(idx);
                        return;
                    }
                    self.ref_register(key);
                }
                _ => {}
            }
            // Package serialization may compile a closure without changing
            // its live body. Only session writers can allocate a new pool.
            let mut emitted = None;
            if let Some(RObject::Closure { body, .. }) = self.heap.object(current) {
                let body = *body;
                emitted = self.heap.compiled_body(current);
                if emitted.is_none()
                    && crate::eval::jit::compile_packages(&self.heap)
                    && self.heap.get(current).is_some_and(|slot| !slot.flags.s4())
                    && let (Access::Session(heap), Access::Session(names)) =
                        (&mut self.heap, &mut self.interner)
                {
                    match crate::eval::jit::compile_leaf(heap, names, body) {
                        Ok(Some(code)) => {
                            let roots =
                                compiled_roots.get_or_insert_with(|| heap.eval.eval_roots.frame());
                            emitted = Some(roots.protect(code));
                        }
                        Ok(None) => {}
                        Err(error) => {
                            self.failure = Some(error.into());
                            return;
                        }
                    }
                }
            }
            let Some(slot) = self.heap.get(current) else {
                self.buffer.out_int(NILVALUE_SXP as i32);
                return;
            };
            let attrib = slot.attrib;
            let hasattr = attrib != ValueId::NIL;
            // The S4 marker is bit 4 of the gp word, independent of both
            // the storage type and the presence of a class attribute.
            // Reference tokens, symbols and environments bypass this path.
            let mut flags = if slot.flags.s4() { S4_OBJECT_BIT } else { 0 };
            if hasattr && self.has_class_attrib(attrib) {
                flags |= IS_OBJECT_BIT;
            }
            if self.version == 3 {
                let sequence = match &slot.body {
                    RObject::Altrep(provider) => provider
                        .compact_integer_sequence()
                        .map(|s| (s.clone(), INTSXP))
                        .or_else(|| {
                            provider
                                .compact_real_sequence()
                                .map(|s| (s.clone(), REALSXP))
                        }),
                    RObject::Real(values)
                        if slot.flags.compact_integer_sequence() && values.len() > 1 =>
                    {
                        CompactSeq::int_range(values[0] as i32, values[values.len() - 1] as i32)
                            .filter(|range| {
                                range.length() == values.len()
                                    && values.iter().enumerate().all(|(i, x)| {
                                        let expected = f64::from(range.first())
                                            + f64::from(range.increment()) * (i as f64);
                                        x.to_bits() == expected.to_bits()
                                    })
                            })
                            .map(|seq| (seq, REALSXP))
                    }
                    RObject::Integer(values)
                        if slot.flags.compact_integer_sequence() && values.len() > 1 =>
                    {
                        CompactSeq::int_range(values[0], values[values.len() - 1])
                            .filter(|range| {
                                // Provenance permits the compact encoding, but the
                                // current payload must still match it in full.
                                range.length() == values.len()
                                    && values.windows(2).all(|pair| {
                                        pair[0].checked_add(range.increment()) == Some(pair[1])
                                    })
                            })
                            .map(|seq| (seq, INTSXP))
                    }
                    _ => None,
                };
                if let Some((sequence, kind)) = sequence {
                    self.write_sequence(&sequence, kind, attrib, flags);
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
            let step = match body {
                RObject::Nil => {
                    self.buffer.out_int(NILVALUE_SXP as i32);
                    return;
                }
                RObject::Symbol { .. } | RObject::Environment { .. } => {
                    // Resolved above — unreachable here.
                    return;
                }
                RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
                    let type_num = if matches!(body, RObject::Language { .. }) {
                        LANGSXP
                    } else if slot.flags.dots() {
                        DOTSXP
                    } else {
                        LISTSXP
                    };
                    let hastag = *tag != ValueId::NIL;
                    flags |= type_num;
                    if hastag {
                        flags |= HAS_TAG_BIT;
                    }
                    self.buffer.out_int(flags as i32);
                    let (car, cdr, tag) = (*car, *cdr, *tag);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    if hastag {
                        self.write_item(tag);
                    }
                    if type_num == LANGSXP
                        && matches!(
                            self.heap.object(car),
                            Some(RObject::Primitive(PrimitiveId::LAZY_PACKAGE_VARIABLE))
                        )
                        && let Some((package, op, member)) = self.database_fetch(cdr)
                    {
                        self.buffer.out_int(SPECIALSXP as i32);
                        self.buffer.out_int(op.len() as i32);
                        self.buffer.out_string(op.as_bytes());
                        self.buffer.out_int(LISTSXP as i32);
                        self.write_item(package);
                        self.buffer.out_int(LISTSXP as i32);
                        self.buffer.out_int(STRSXP as i32);
                        self.buffer.out_int(1);
                        self.write_charsxp(member.as_bytes(), EncMark::Utf8);
                        self.buffer.out_int(NILVALUE_SXP as i32);
                        return;
                    }
                    self.write_item(car);
                    ChainStep::Cdr(cdr)
                }
                RObject::Closure { formals, body, env } => {
                    // Closures always carry the tag bit exactly as GNU —
                    // the tag slot channels the environment through the
                    // shared pairlist machinery.
                    self.buffer.out_int((CLOSXP | HAS_TAG_BIT | flags) as i32);
                    // A deserialized compiled closure keeps the source
                    // expression in its body slot and the original BCODESXP
                    // in the compiled-body side table. GNU's BODY
                    // slot is the bytecode object itself, so the wire form
                    // must prefer that association whenever it exists.
                    let bodyv = emitted.unwrap_or(*body);
                    let (formals, env) = (*formals, *env);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    self.write_item(env);
                    self.write_item(formals);
                    ChainStep::Cdr(bodyv)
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
                    self.buffer.out_int(flags as i32);
                    let (expr, env, v) = (*expr, *env, *v);
                    if hasattr {
                        self.write_item(attrib);
                    }
                    if hastag {
                        self.write_item(env);
                    }
                    self.write_item(v);
                    ChainStep::Cdr(expr)
                }
                RObject::Primitive(id) => {
                    // Lazy namespace promises carry a private fetch primitive with literal
                    // package and member arguments. Encode the portable, unshadowable
                    // namespace lookup instead of emitting an unnamed primitive.
                    let primitive = match *id {
                        PrimitiveId::LAZY_PACKAGE_VARIABLE => PrimitiveId::NS_GET3,
                        other => other,
                    };
                    let kind = gnu_primitive_type(primitive);
                    self.buffer.out_int((kind | flags) as i32);
                    let name = (self.prim_name)(primitive).unwrap_or_default();
                    self.buffer.out_int(name.len() as i32);
                    self.buffer.out_string(name.as_bytes());
                    ChainStep::None
                }
                RObject::Logical(items) => {
                    self.buffer.out_int((LGLSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    for item in items {
                        self.buffer.out_int(*item);
                    }
                    ChainStep::None
                }
                RObject::Integer(items) => {
                    self.buffer.out_int((INTSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    for item in items {
                        self.buffer.out_int(*item);
                    }
                    ChainStep::None
                }
                RObject::Real(items) => {
                    self.buffer.out_int((REALSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    for item in items {
                        self.buffer.out_real(*item);
                    }
                    ChainStep::None
                }
                RObject::Complex(items) => {
                    self.buffer.out_int((CPLXSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    for item in items {
                        self.buffer.out_real(item.r);
                        self.buffer.out_real(item.i);
                    }
                    ChainStep::None
                }
                RObject::String(items) => {
                    self.buffer.out_int((STRSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_string_element(item);
                    }
                    ChainStep::None
                }
                RObject::Raw(items) => {
                    self.buffer.out_int((RAWSXP | flags) as i32);
                    self.buffer.write_length(items.len());
                    for item in items {
                        self.buffer.out_byte(*item);
                    }
                    ChainStep::None
                }
                RObject::List(items) | RObject::Expression(items) => {
                    let type_num = if matches!(body, RObject::Expression(_)) {
                        EXPRSXP
                    } else {
                        VECSXP
                    };
                    self.buffer.out_int((type_num | flags) as i32);
                    self.buffer.write_length(items.len());
                    let items = items.clone();
                    for item in items {
                        self.write_item(item);
                    }
                    ChainStep::None
                }
                RObject::Bytecode(chunk) => {
                    self.buffer.out_int((BCODESXP | flags) as i32);
                    let chunk = chunk.clone();
                    self.write_bc(&chunk);
                    ChainStep::None
                }
                RObject::External(payload) => {
                    if let Some(pointer) = payload.downcast_ref::<ExternalPointer>() {
                        let (protected, tag) = (pointer.protected, pointer.tag);
                        self.buffer.out_int((EXTPTRSXP | flags) as i32);
                        self.write_item(protected);
                        self.write_item(tag);
                    } else if let Some(resource) = payload.downcast_ref::<TaggedResource>() {
                        // The wire format carries no address. Decoding creates
                        // a normal ExternalPointer, never a live resource.
                        let tag = resource.tag;
                        self.buffer.out_int((EXTPTRSXP | flags) as i32);
                        self.write_item(ValueId::NIL);
                        self.write_symbol_name(tag);
                    } else {
                        self.buffer.out_int(NILVALUE_SXP as i32);
                        return;
                    }
                    ChainStep::None
                }
                RObject::WeakRef { .. } => {
                    // GNU serializes only the weakref shell; key, value and
                    // finalizer deliberately do not cross the wire.
                    self.buffer.out_int((WEAKREFSXP | flags) as i32);
                    ChainStep::None
                }
                RObject::S4Object => {
                    self.buffer.out_int((S4SXP | flags) as i32);
                    ChainStep::None
                }
                _ => {
                    // Bytecode, external pointers, weak references and
                    // invalid ALTREP remnants degrade to the nil reference
                    // exactly as the canonical writer treats
                    // unrepresentable objects.
                    self.buffer.out_int(NILVALUE_SXP as i32);
                    return;
                }
            };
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
}

/// Encode one object graph — the RDS single-object shape exactly as
/// GNU's R_Serialize frames it: container magic, version header, then
/// the object through the reference-tracked writer.
pub fn encode_rds(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    format: WireFormat,
    version: u32,
    prim_name: &dyn Fn(PrimitiveId) -> Option<String>,
) -> Vec<u8> {
    encode_rds_with_persistent_namer(heap, interner, value, format, version, prim_name, None)
}

pub fn encode_rds_with_persistent_namer(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    format: WireFormat,
    version: u32,
    prim_name: &dyn Fn(PrimitiveId) -> Option<String>,
    persistent_namer: Option<&PersistentNamer<'_>>,
) -> Vec<u8> {
    let mut writer = Writer {
        version,
        buffer: Buffer::header(version, format, heap.io.native_encoding),
        heap: Access::Shared(heap),
        interner: Access::Shared(interner),
        refs: Default::default(),
        reference_count: 0,
        prim_name,
        persistent_namer,
        hook: ValueId::NIL,
        failure: None,
    };
    writer.write_item(value);
    writer.buffer.out
}

pub fn encode_public(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    format: WireFormat,
    version: u32,
    prim_name: &dyn Fn(PrimitiveId) -> Option<String>,
    hook: ValueId,
) -> Result<Vec<u8>, RSignal> {
    // A callback can mutate a frame after its entries were snapshotted. Keep
    // those detached edges live until the final byte has been emitted.
    let _guard = heap.enter_opaque_primitive();
    let mut writer = Writer {
        version,
        buffer: Buffer::header(version, format, heap.io.native_encoding),
        heap: Access::Session(heap),
        interner: Access::Session(interner),
        refs: Default::default(),
        reference_count: 0,
        prim_name,
        persistent_namer: None,
        hook,
        failure: None,
    };
    writer.write_item(value);
    match writer.failure {
        Some(signal) => Err(signal),
        None => Ok(writer.buffer.out),
    }
}
