//! Baked package lazy-load database access.
//!
//! The conversion assets carry GNU's lazy database in a compact per-record
//! container: `index.rds` maps variable and persistent-environment names to
//! `(offset, size)` pairs in `<pkg>.rdb`; each record is a big-endian
//! uncompressed length followed by one zlib stream whose plaintext is a
//! complete RBG1 frame. This module owns the inventory and byte-container
//! mechanics. Namespace construction and the hidden fetch primitive build
//! on these primitives without ever re-parsing the database layout.

use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{RObject, TaggedResource};
use std::io::Read;

pub use crate::native_inventory::NativeRoutineRegistration;
pub(crate) mod lookup;
pub(crate) use lookup::registration as native_registration_of;

/// One baked package database and its registration metadata.
pub struct PackageAsset {
    pub name: &'static str,
    pub index: &'static [u8],
    pub database: &'static [u8],
    pub exports: &'static [u8],
    pub imports: Option<&'static [u8]>,
    pub s3methods: &'static [u8],
}

/// The package set whose lazy databases ship in the pinned conversion.
/// stats4 and tools are registered exactly as the existing export-manifest
/// arrangement does, even though they are not default search-path packages.
pub static PACKAGE_ASSETS: &[PackageAsset] = &[
    PackageAsset {
        name: "stats",
        index: include_bytes!("assets/packages/stats/index.rds"),
        database: include_bytes!("assets/packages/stats/stats.rdb"),
        exports: include_bytes!("assets/packages/stats/exports.rds"),
        imports: Some(include_bytes!("assets/packages/stats/imports.rds")),
        s3methods: include_bytes!("assets/packages/stats/S3methods.rds"),
    },
    PackageAsset {
        name: "utils",
        index: include_bytes!("assets/packages/utils/index.rds"),
        database: include_bytes!("assets/packages/utils/utils.rdb"),
        exports: include_bytes!("assets/packages/utils/exports.rds"),
        imports: None,
        s3methods: include_bytes!("assets/packages/utils/S3methods.rds"),
    },
    PackageAsset {
        name: "graphics",
        index: include_bytes!("assets/packages/graphics/index.rds"),
        database: include_bytes!("assets/packages/graphics/graphics.rdb"),
        exports: include_bytes!("assets/packages/graphics/exports.rds"),
        imports: Some(include_bytes!("assets/packages/graphics/imports.rds")),
        s3methods: include_bytes!("assets/packages/graphics/S3methods.rds"),
    },
    PackageAsset {
        name: "grDevices",
        index: include_bytes!("assets/packages/grDevices/index.rds"),
        database: include_bytes!("assets/packages/grDevices/grDevices.rdb"),
        exports: include_bytes!("assets/packages/grDevices/exports.rds"),
        imports: None,
        s3methods: include_bytes!("assets/packages/grDevices/S3methods.rds"),
    },
    PackageAsset {
        name: "methods",
        index: include_bytes!("assets/methods/index.rds"),
        database: include_bytes!("assets/methods/methods.rdb"),
        exports: include_bytes!("assets/methods/exports.rds"),
        imports: None,
        s3methods: include_bytes!("assets/methods/S3methods.rds"),
    },
    PackageAsset {
        name: "stats4",
        index: include_bytes!("assets/packages/stats4/index.rds"),
        database: include_bytes!("assets/packages/stats4/stats4.rdb"),
        exports: include_bytes!("assets/packages/stats4/exports.rds"),
        imports: Some(include_bytes!("assets/packages/stats4/imports.rds")),
        s3methods: include_bytes!("assets/packages/stats4/S3methods.rds"),
    },
    PackageAsset {
        name: "tools",
        #[cfg(all(target_arch = "wasm32", feature = "browser-analysis-tools"))]
        index: include_bytes!("assets/packages/tools/browser-analysis/index.rds"),
        #[cfg(all(target_arch = "wasm32", feature = "browser-analysis-tools"))]
        database: include_bytes!(concat!(env!("OUT_DIR"), "/tools-analysis.rdb")),
        #[cfg(not(all(target_arch = "wasm32", feature = "browser-analysis-tools")))]
        index: include_bytes!("assets/packages/tools/index.rds"),
        #[cfg(not(all(target_arch = "wasm32", feature = "browser-analysis-tools")))]
        database: include_bytes!("assets/packages/tools/tools.rdb"),
        exports: include_bytes!("assets/packages/tools/exports.rds"),
        imports: None,
        s3methods: include_bytes!("assets/packages/tools/S3methods.rds"),
    },
];

fn small_string(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    heap.alloc(RObject::String(vec![interner.intern_string(text)]))
}

fn tagged_resource(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tag: &'static str,
    class: &str,
    payload: impl std::any::Any,
) -> ValueId {
    let object = heap.alloc(RObject::External(std::rc::Rc::new(TaggedResource {
        tag,
        payload: Box::new(payload),
    })));
    let class = small_string(heap, interner, class);
    r_core::prim::copy_with_attrib(heap, interner, object, "class", class)
        .expect("external resources accept a class")
}

fn native_dll_info(heap: &mut Heap, interner: &mut SymbolInterner, package: &str) -> ValueId {
    let name = small_string(heap, interner, package);
    let path = small_string(heap, interner, &format!("baked:{package}"));
    let dynamic = heap.alloc(RObject::Logical(vec![0]));
    let force = heap.alloc(RObject::Logical(vec![1]));
    let handle = tagged_resource(heap, interner, "DLLHandle", "DLLHandle", ());
    let info = tagged_resource(
        heap,
        interner,
        "DLLInfo",
        "DLLInfoReference",
        lookup::DllInfoReference(package.to_owned()),
    );
    let dll = heap.alloc(RObject::List(vec![
        name, path, dynamic, handle, info, force,
    ]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("name"),
        interner.intern_string("path"),
        interner.intern_string("dynamicLookup"),
        interner.intern_string("handle"),
        interner.intern_string("info"),
        interner.intern_string("forceSymbols"),
    ]));
    let dll = r_core::prim::copy_with_attrib(heap, interner, dll, "names", names).unwrap_or(dll);
    let class = heap.alloc(RObject::String(vec![interner.intern_string("DLLInfo")]));
    r_core::prim::copy_with_attrib(heap, interner, dll, "class", class).unwrap_or(dll)
}

// A private payload, not the editable class or list metadata, identifies
// a built-in routine. An unserialized external pointer has no authority.
#[derive(Clone, Debug)]
struct RegisteredAddress {
    declaration: NativeRoutineRegistration,
    binding: r_core::intern::SymId,
    identity: std::rc::Rc<()>,
}

#[cfg(test)]
pub(crate) fn make_native_symbol_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
) -> ValueId {
    let dll = native_dll_info(heap, interner, registration.package);
    make_symbol_for_dll(heap, interner, registration, dll)
}

/// Source packages use the same provider lifetime as the baked inventory.
/// Every address has a distinct declaration, but all routines registered
/// together must return the same DLL handle and DLLInfoReference.
pub(crate) fn install_source_native_symbols(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    registrations: &[NativeRoutineRegistration],
) -> Result<(), r_core::eval::EvalError> {
    let Some(first) = registrations.first() else {
        return Ok(());
    };
    let roots = heap.eval.eval_roots.frame();
    let dll = roots.protect(native_dll_info(heap, interner, first.package));
    for registration in registrations {
        let symbol = make_symbol_for_dll(heap, interner, registration, dll);
        env::define(
            heap,
            namespace,
            interner.intern_symbol(registration.binding),
            symbol,
        )
        .map_err(|_| r_core::eval::EvalError::TypeError("cannot define package native routine"))?;
    }
    Ok(())
}

fn make_symbol_for_dll(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
    dll: ValueId,
) -> ValueId {
    let name = small_string(heap, interner, registration.symbol);
    let registered = RegisteredAddress {
        declaration: registration.clone(),
        binding: interner.intern_symbol(registration.binding),
        identity: std::rc::Rc::new(()),
    };
    let address = tagged_resource(
        heap,
        interner,
        "registered native symbol",
        "RegisteredNativeSymbol",
        registered,
    );
    native_symbol_list(heap, interner, registration, name, address, dll)
}

fn native_symbol_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
    name: ValueId,
    address: ValueId,
    dll: ValueId,
) -> ValueId {
    let arity = heap.alloc(RObject::Integer(vec![registration.arity]));
    let object = heap.alloc(RObject::List(vec![name, address, dll, arity]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("name"),
        interner.intern_string("address"),
        interner.intern_string("dll"),
        interner.intern_string("numParameters"),
    ]));
    let object =
        r_core::prim::copy_with_attrib(heap, interner, object, "names", names).unwrap_or(object);
    let interface = format!("{}Routine", registration.interface);
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string(&interface),
        interner.intern_string("NativeSymbolInfo"),
    ]));
    r_core::prim::copy_with_attrib(heap, interner, object, "class", class).unwrap_or(object)
}

// src/main/registration.c is separate from the generated package init.c
// inventory. Keep GNU registration order, including the hidden base bindings.
const fn base_routine(
    binding: &'static str,
    symbol: &'static str,
    interface: &'static str,
    arity: i32,
) -> NativeRoutineRegistration {
    NativeRoutineRegistration {
        package: "base",
        binding,
        symbol,
        interface,
        arity,
    }
}

pub(crate) const BASE_REGISTRATIONS: &[NativeRoutineRegistration] = &[
    base_routine(".C_R_addTaskCallback", "R_addTaskCallback", "Call", 4),
    base_routine(
        ".C_R_getTaskCallbackNames",
        "R_getTaskCallbackNames",
        "Call",
        0,
    ),
    base_routine(".C_R_removeTaskCallback", "R_removeTaskCallback", "Call", 1),
    base_routine(".F_dqrcf", "dqrcf", "Fortran", 8),
    base_routine(".F_dqrdc2", "dqrdc2", "Fortran", 9),
    base_routine(".F_dqrqty", "dqrqty", "Fortran", 7),
    base_routine(".F_dqrqy", "dqrqy", "Fortran", 7),
    base_routine(".F_dqrrsd", "dqrrsd", "Fortran", 7),
    base_routine(".F_dqrxb", "dqrxb", "Fortran", 7),
    base_routine(".F_dtrco", "dtrco", "Fortran", 6),
];

pub fn install_registered_native_symbols(heap: &mut Heap, interner: &mut SymbolInterner) {
    let dll = native_dll_info(heap, interner, "base");
    for declaration in BASE_REGISTRATIONS {
        let symbol = make_symbol_for_dll(heap, interner, declaration, dll);
        let binding = interner.intern_symbol(declaration.binding);
        for target in [heap.packages.base_env_id, heap.packages.base_namespace_id]
            .into_iter()
            .flatten()
        {
            env::define(heap, target, binding, symbol)
                .expect("base must admit registered symbols before namespace sealing");
        }
    }
    let mut providers = std::collections::BTreeMap::new();
    for registration in crate::native_inventory::baked_native_inventory() {
        let Some(namespace) = heap
            .packages
            .package_registry
            .get(registration.package)
            .copied()
        else {
            continue;
        };
        let dll = *providers
            .entry(registration.package)
            .or_insert_with(|| native_dll_info(heap, interner, registration.package));
        let symbol = make_symbol_for_dll(heap, interner, registration, dll);
        let binding = interner.intern_symbol(registration.binding);
        let _ = r_core::env::define(heap, namespace, binding, symbol);
    }
}

pub fn asset_for_package(name: &str) -> Option<&'static PackageAsset> {
    PACKAGE_ASSETS.iter().find(|asset| asset.name == name)
}

/// Inflate the outer gzip wrapper used for the metadata RDS assets. The
/// plaintext is itself a complete RBG1 frame; the frame's own compression
/// byte is independent of this transport wrapper.
pub fn inflate_outer_gzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .ok()?;
    if out.starts_with(b"RBG1") {
        Some(out)
    } else {
        None
    }
}

/// Slice and inflate one concatenated lazy-database record. The size in
/// the index includes the four-byte length prefix and the compressed zlib
/// stream exactly as GNU's file offsets arrange.
pub fn inflate_package_record(database: &[u8], offset: u32, size: u32) -> Option<Vec<u8>> {
    let start = usize::try_from(offset).ok()?;
    let len = usize::try_from(size).ok()?;
    let end = start.checked_add(len)?;
    let slice = database.get(start..end)?;
    let expected = u32::from_be_bytes(slice.get(..4)?.try_into().ok()?) as usize;
    let compressed = slice.get(4..)?;
    let mut out = Vec::with_capacity(expected);
    flate2::read::ZlibDecoder::new(compressed)
        .read_to_end(&mut out)
        .ok()?;
    if out.len() == expected && out.starts_with(b"RBG1") {
        Some(out)
    } else {
        None
    }
}

fn vector_elements(heap: &Heap, value: ValueId) -> Vec<ValueId> {
    match heap.object(value) {
        Some(RObject::List(items)) | Some(RObject::Expression(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn string_elements(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    match heap.object(value) {
        Some(RObject::String(items)) => items
            .iter()
            .map(|item| interner.string_text(*item).to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn integer_pair(heap: &Heap, value: ValueId) -> Option<(u32, u32)> {
    match heap.object(value) {
        Some(RObject::Integer(items)) if items.len() >= 2 => {
            let offset = u32::try_from(items[0]).ok()?;
            let size = u32::try_from(items[1]).ok()?;
            Some((offset, size))
        }
        _ => None,
    }
}

/// Decode one named inventory vector — the `variables` or `references`
/// element of the lazy database index. Every entry is an integer offset/size
/// pair and the vector's names attribute supplies the key order exactly as
/// GNU serialization arranges.
fn decode_offset_inventory(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<std::collections::HashMap<String, (u32, u32)>> {
    let elements = vector_elements(heap, value);
    let names_id = r_core::attrib::get_attrib(heap, interner, value, "names")?;
    let names = string_elements(heap, interner, names_id);
    if names.len() != elements.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(elements.len());
    for (name, element) in names.into_iter().zip(elements) {
        let pair = integer_pair(heap, element)?;
        out.insert(name, pair);
    }
    Some(out)
}

type RecordInventory = std::collections::HashMap<String, (u32, u32)>;

/// Decode a baked `index.rds` inventory into the runtime side-table shape.
pub fn decode_index_inventory(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    index_bytes: &[u8],
    default_env: ValueId,
) -> Option<(RecordInventory, RecordInventory, bool)> {
    let frame = inflate_outer_gzip(index_bytes)?;
    let root = r_core::rbg1::decode_rds(heap, interner, &frame, default_env)?;
    let fields = vector_elements(heap, root);
    if fields.len() != 3 {
        return None;
    }
    let variables = decode_offset_inventory(heap, interner, fields[0])?;
    let references = decode_offset_inventory(heap, interner, fields[1])?;
    let compressed = match heap.object(fields[2]) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) != 0,
        _ => false,
    };
    Some((variables, references, compressed))
}

// ---------------------------------------------------------------------------
// Namespace construction and lazy record materialization
// ---------------------------------------------------------------------------

use r_core::env;

fn set_attributes_from_named_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    attributes: ValueId,
) {
    if attributes == ValueId::NIL {
        return;
    }
    let items = vector_elements(heap, attributes);
    if items.is_empty() {
        return;
    }
    let names = r_core::attrib::get_attrib(heap, interner, attributes, "names")
        .map(|id| string_elements(heap, interner, id))
        .unwrap_or_default();
    if names.len() != items.len() {
        return;
    }
    let mut chain = ValueId::NIL;
    for (name, value) in names.into_iter().zip(items).rev() {
        let sym = interner.intern_symbol(&name);
        let tag = heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        chain = heap.alloc(RObject::Pairlist {
            car: value,
            cdr: chain,
            tag,
        });
    }
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = chain;
    }
}

/// Stamp an environment's printed name through the same `name` attribute
/// channel GNU's environmentName reads.
pub fn name_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    label: &str,
) {
    let value = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
    add_environment_attribute(heap, interner, target, "name", value);
}

fn add_environment_attribute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    name: &str,
    value: ValueId,
) {
    let tag = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol(name),
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let prior = heap.get(target).map(|s| s.attrib).unwrap_or(ValueId::NIL);
    let attrs = heap.alloc(RObject::Pairlist {
        car: value,
        cdr: prior,
        tag,
    });
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = attrs;
    }
}

/// Attach the package's own location. Built-in package paths are stable
/// identifiers shared by the namespace metadata and each attachment.
pub(crate) fn name_package_attachment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    attached: ValueId,
    namespace: ValueId,
    name: &str,
) {
    let info = interner.intern_symbol(".__NAMESPACE__.");
    let path = interner.intern_symbol("path");
    if let Some(binding) = env::lookup_in_frame(heap, namespace, info)
        && let Some(location) = env::lookup_in_frame(heap, binding.value, path)
    {
        add_environment_attribute(heap, interner, attached, "path", location.value);
    }
    // Attributes are prepended. GNU exposes name before path.
    name_environment(heap, interner, attached, &format!("package:{name}"));
}

pub(crate) fn builtin_package_path(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
) -> ValueId {
    heap.alloc(RObject::String(vec![interner.intern_string(&format!(
        "{}/{name}",
        crate::assets::BAKED_LIBRARY_ROOT
    ))]))
}

fn logical_true(heap: &Heap, value: ValueId) -> bool {
    matches!(heap.object(value), Some(RObject::Logical(items)) if items.first().copied().unwrap_or(0) != 0)
}

/// One persistent-reference decode, with every encountered reference key
/// recorded by the resolver. The resolver itself only consults the cloned
/// placeholder map; mutable heap work resumes after decoding, exactly the
/// non-reentrant discipline the codec documents.
fn decode_record_with_references(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    offset: u32,
    size: u32,
    default_env: ValueId,
) -> Option<(ValueId, Vec<String>)> {
    let asset = asset_for_package(package)?;
    let frame = inflate_package_record(asset.database, offset, size)?;
    let placeholders: std::collections::HashMap<String, ValueId> = heap
        .packages
        .namespace_runtime
        .get(package)
        .map(|runtime| runtime.reference_envs.clone())
        .unwrap_or_default();
    let encountered = std::cell::RefCell::new(Vec::new());
    let resolver = |key: &str| {
        encountered.borrow_mut().push(key.to_string());
        placeholders.get(key).copied()
    };
    let root = r_core::rbg1::decode_bundled_rds(
        heap,
        interner,
        &frame,
        default_env,
        &resolver,
        |heap, interner, name| {
            // A baked reference can reactivate a session-owned namespace,
            // never search library paths or run external package code.
            asset_for_package(name)?;
            heap.packages.namespace_runtime.get(name)?.namespace_env?;
            crate::primitives::load_namespace_impl(heap, interner, name).ok()
        },
    )?;
    Some((root, encountered.into_inner()))
}

/// Only unrecognized legacy wrappers still need their final source edge.
/// RBG1 links GNU bytecode closures, including nested ones, during decode.
pub fn rewrite_bytecode_bodies(heap: &mut Heap, root: ValueId) {
    fn bytecode_source(heap: &Heap, value: ValueId) -> Option<ValueId> {
        match heap.object(value) {
            Some(RObject::Bytecode(chunk)) if chunk.code.is_empty() => {
                chunk.constants.last().copied()
            }
            _ => None,
        }
    }
    fn visit(heap: &mut Heap, value: ValueId, seen: &mut std::collections::HashSet<ValueId>) {
        if value.is_sentinel() || !seen.insert(value) {
            return;
        }
        let attrib = heap
            .get(value)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let body = heap.object(value).cloned();
        match body {
            Some(RObject::Closure { formals, body, .. }) => {
                let source = bytecode_source(heap, body).unwrap_or(body);
                if source != body
                    && let Some(RObject::Closure { body: slot, .. }) = heap.object_mut(value)
                {
                    *slot = source;
                }
                visit(heap, formals, seen);
                visit(heap, source, seen);
            }
            Some(RObject::Pairlist { car, cdr, tag })
            | Some(RObject::Language { car, cdr, tag }) => {
                visit(heap, car, seen);
                visit(heap, cdr, seen);
                visit(heap, tag, seen);
            }
            Some(RObject::List(items)) | Some(RObject::Expression(items)) => {
                for item in items {
                    visit(heap, item, seen);
                }
            }
            Some(RObject::Promise { expr, value, .. }) => {
                visit(heap, expr, seen);
                visit(heap, value, seen);
            }
            Some(RObject::Bytecode(chunk)) => {
                for item in chunk.constants.iter().copied() {
                    visit(heap, item, seen);
                }
            }
            _ => {}
        }
        if attrib != ValueId::NIL {
            visit(heap, attrib, seen);
        }
    }
    let mut seen = std::collections::HashSet::new();
    visit(heap, root, &mut seen);
}

/// Materialize one persistent environment record into its already allocated
/// placeholder. The conversion invariant is that the record root is the
/// five-field list lazyload's envhook consumes: bindings, enclosure,
/// attributes, isS4, locked.
pub(crate) fn install_reference_record(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    environment: ValueId,
    record: ValueId,
) -> Option<()> {
    let fields = vector_elements(heap, record);
    if fields.len() != 5 {
        return None;
    }
    let bindings = fields[0];
    let enclosure = fields[1];
    let attributes = fields[2];
    let is_s4 = fields[3];
    let locked = fields[4];

    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(environment) {
        *enclos = if enclosure == ValueId::NIL {
            ValueId::EMPTY_ENV
        } else {
            enclosure
        };
    } else {
        return None;
    }

    let items = vector_elements(heap, bindings);
    let names = r_core::attrib::get_attrib(heap, interner, bindings, "names")
        .map(|id| string_elements(heap, interner, id))
        .unwrap_or_default();
    if names.len() == items.len() {
        for (name, value) in names.into_iter().zip(items) {
            let sym = interner.intern_symbol(&name);
            let _ = env::define(heap, environment, sym, value);
        }
    }
    set_attributes_from_named_list(heap, interner, environment, attributes);
    if logical_true(heap, is_s4)
        && let Some(slot) = heap.get_mut(environment)
    {
        slot.flags.s4 = true;
    }
    if logical_true(heap, locked) {
        let _ = env::lock_environment(heap, environment);
    }
    Some(())
}

/// Materialize a reference key and every persistent reference encountered
/// while decoding it. Keys are marked before decoding, mirroring envhook's
/// placeholder-before-fetch recursion rule: cyclic environment graphs share
/// the placeholder identity instead of descending forever.
pub fn ensure_reference_materialized(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    key: &str,
) -> Option<ValueId> {
    let mut queue = vec![key.to_string()];
    let mut queued = std::collections::HashSet::new();
    queued.insert(key.to_string());
    while let Some(current) = queue.pop() {
        let already = heap
            .packages
            .namespace_runtime
            .get(package)
            .is_some_and(|runtime| runtime.materialized_references.contains(&current));
        if already {
            continue;
        }
        let (offset, size, environment) = {
            let runtime = heap.packages.namespace_runtime.get_mut(package)?;
            runtime.materialized_references.insert(current.clone());
            let pair = *runtime.references.get(&current)?;
            let environment = *runtime.reference_envs.get(&current)?;
            (pair.0, pair.1, environment)
        };
        let namespace = heap
            .packages
            .package_registry
            .get(package)
            .copied()
            .unwrap_or(ValueId::EMPTY_ENV);
        let (record, encountered) =
            decode_record_with_references(heap, interner, package, offset, size, namespace)?;
        rewrite_bytecode_bodies(heap, record);
        install_reference_record(heap, interner, environment, record)?;
        for dependency in encountered {
            if queued.insert(dependency.clone()) {
                queue.push(dependency);
            }
        }
    }
    heap.packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.reference_envs.get(key).copied())
}

/// Decode one variable record on first force. Persistent references resolve
/// to preallocated placeholders; after the graph exists, every reference it
/// touched is materialized into those same identities before the value is
/// exposed to user code.
pub fn load_package_variable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
) -> Option<ValueId> {
    if package == "datasets" {
        let namespace = heap.packages.package_registry.get(package).copied()?;
        return crate::datasets::load_dataset(heap, interner, name, namespace);
    }
    if package == "stats"
        && let Some(rhs_source) = crate::assets::stats_lazy_overlay(name)
    {
        let namespace = heap
            .packages
            .package_registry
            .get(package)
            .copied()
            .or_else(|| {
                heap.packages
                    .namespace_runtime
                    .get(package)
                    .and_then(|runtime| runtime.namespace_env)
            })?;
        let expressions =
            r_core::parser::parse_native_expressions(rhs_source, heap, interner).ok()?;
        let &expr = expressions.first()?;
        let roots = heap.eval.eval_roots.frame();
        roots.protect(expr);
        return r_core::eval::eval(heap, interner, expr, namespace).ok();
    }
    if let Some(value) = crate::lazyload::load_database_variable(heap, interner, package, name) {
        return Some(value);
    }
    let (offset, size) = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.variables.get(name).copied())?;
    let namespace = heap
        .packages
        .package_registry
        .get(package)
        .copied()
        .unwrap_or(ValueId::EMPTY_ENV);
    let (value, encountered) =
        decode_record_with_references(heap, interner, package, offset, size, namespace)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    rewrite_bytecode_bodies(heap, value);
    for key in encountered {
        ensure_reference_materialized(heap, interner, package, &key)?;
    }
    Some(value)
}

/// Construct the hidden fetch call promise for one namespace binding. The
/// primitive object is placed directly in the call head, so user bindings
/// cannot shadow the loader and the promise itself remains an ordinary R
/// promise in every introspection channel.
pub fn make_lazy_variable_promise(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
    namespace: ValueId,
) -> ValueId {
    let primitive = heap.alloc(RObject::Primitive(crate::primitives::LAZY_PACKAGE_VARIABLE));
    let package_value = heap.alloc(RObject::String(vec![interner.intern_string(package)]));
    lazy_variable_promise(heap, interner, primitive, package_value, name, namespace)
}

pub(crate) fn make_lazy_variable_promise_shared(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    primitive: ValueId,
    package_value: ValueId,
    name: &str,
    namespace: ValueId,
) -> ValueId {
    lazy_variable_promise(heap, interner, primitive, package_value, name, namespace)
}

fn lazy_variable_promise(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    primitive: ValueId,
    package_value: ValueId,
    name: &str,
    namespace: ValueId,
) -> ValueId {
    let name_value = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
    let tail = heap.alloc(RObject::Pairlist {
        car: name_value,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: package_value,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car: primitive,
        cdr: args,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Promise {
        expr: call,
        env: namespace,
        value: ValueId::UNBOUND,
    })
}

fn decode_metadata_asset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Option<ValueId> {
    let frame = inflate_outer_gzip(bytes)?;
    r_core::rbg1::decode_rds(heap, interner, &frame, default_env)
}

fn decode_export_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Vec<String> {
    decode_metadata_asset(heap, interner, bytes, default_env)
        .map(|value| string_elements(heap, interner, value))
        .unwrap_or_default()
}

fn named_list_parts(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<(String, ValueId)> {
    let items = vector_elements(heap, value);
    let names = r_core::attrib::get_attrib(heap, interner, value, "names")
        .map(|id| string_elements(heap, interner, id))
        .unwrap_or_default();
    if names.len() != items.len() {
        Vec::new()
    } else {
        names.into_iter().zip(items).collect()
    }
}

/// Populate one namespace's exports environment with GNU's character
/// indirection bindings. Conversion stores the resolved export target vector
/// in exports.rds; aliases that differ from their target are a later
/// metadata refinement, but the overwhelmingly common identity indirection
/// is exactly GNU's object shape.
fn populate_exports_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    asset: &PackageAsset,
) {
    let Some((exports_env, namespace)) =
        heap.packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| {
                runtime
                    .exports_env
                    .zip(heap.packages.package_registry.get(package).copied())
            })
    else {
        return;
    };
    for target in decode_export_names(heap, interner, asset.exports, namespace) {
        let sym = interner.intern_symbol(&target);
        let indirection = heap.alloc(RObject::String(vec![interner.intern_string(&target)]));
        let _ = env::define(heap, exports_env, sym, indirection);
    }
}

/// Resolve one provider object through the export indirection exactly as
/// namespaceImportFrom arranges. The exports frame proves that the target is
/// exported and supplies GNU's character indirection; the value itself then
/// resolves from the provider namespace with inheritance, so a re-exported
/// base object such as graphics' `plot` reaches the base namespace while an
/// ordinary package export keeps the provider namespace's own binding cell
/// value and lazy promise shape.
pub(crate) fn resolve_imported_binding(
    heap: &Heap,
    interner: &mut SymbolInterner,
    provider_ns: ValueId,
    provider_exports: Option<ValueId>,
    target: &str,
) -> Option<r_core::object::Binding> {
    let target_sym = interner.intern_symbol(target);
    let mut resolved_target = target.to_string();
    if let Some(exports) = provider_exports {
        let export_binding = env::lookup_in_frame(heap, exports, target_sym)?;
        resolved_target = string_elements(heap, interner, export_binding.value)
            .into_iter()
            .next()
            .unwrap_or_else(|| target.to_string());
    }
    let resolved_sym = interner.intern_symbol(&resolved_target);
    env::lookup(heap, provider_ns, resolved_sym).map(|(_, binding)| binding)
}

/// Copy imported bindings into the namespace's imports environment. GNU's
/// imports frame contains only the declared non-base imports: whole-package
/// imports copy that dependency's exports, selective imports copy the
/// declared targets under their local aliases. Base is never copied because
/// the base namespace is the imports frame's enclosure.
fn populate_imports_environment(heap: &mut Heap, interner: &mut SymbolInterner, package: &str) {
    let Some((imports_env, namespace)) =
        heap.packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| {
                runtime
                    .imports_env
                    .zip(heap.packages.package_registry.get(package).copied())
            })
    else {
        return;
    };
    // Bootstrap refreshes imports after package overlays. Rebuilding the
    // small declared frame keeps stale lazy provider objects from surviving
    // that refresh; user code never observes this internal reconstruction.
    for sym in env::frame_symbols(heap, imports_env) {
        let _ = env::remove(heap, imports_env, sym);
    }
    let metadata_sym = interner.intern_symbol(".__NAMESPACE__.");
    let Some(metadata_env) = env::lookup_in_frame(heap, namespace, metadata_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
    else {
        return;
    };
    let imports_sym = interner.intern_symbol("imports");
    let Some(binding) = env::lookup_in_frame(heap, metadata_env, imports_sym) else {
        return;
    };
    for (provider, spec) in named_list_parts(heap, interner, binding.value) {
        if provider == "base" {
            continue;
        }
        let Some(provider_ns) = heap.packages.package_registry.get(&provider).copied() else {
            continue;
        };
        let provider_exports = heap
            .packages
            .namespace_runtime
            .get(&provider)
            .and_then(|runtime| runtime.exports_env);
        if logical_true(heap, spec) {
            if let Some(exports) = provider_exports {
                for export_sym in env::frame_symbols(heap, exports) {
                    let target = interner.symbol_name(export_sym).to_string();
                    if let Some(provider_binding) = resolve_imported_binding(
                        heap,
                        interner,
                        provider_ns,
                        Some(exports),
                        &target,
                    ) {
                        let _ = env::define(heap, imports_env, export_sym, provider_binding.value);
                    }
                }
            }
            continue;
        }
        let targets = string_elements(heap, interner, spec);
        let aliases = r_core::attrib::get_attrib(heap, interner, spec, "names")
            .map(|id| string_elements(heap, interner, id))
            .filter(|names| names.len() == targets.len())
            .unwrap_or_else(|| targets.clone());
        for (alias, target) in aliases.into_iter().zip(targets) {
            if let Some(provider_binding) =
                resolve_imported_binding(heap, interner, provider_ns, provider_exports, &target)
            {
                let alias_sym = interner.intern_symbol(&alias);
                let _ = env::define(heap, imports_env, alias_sym, provider_binding.value);
            }
        }
    }
}

/// The known-generic table from base/R/zzz.R. Registration uses it before
/// walking the imports chain, exactly as GNU's namespace loader does.
fn known_s3_generic_home(generic: &str) -> Option<&'static str> {
    const BASE: &[&str] = &[
        "Math",
        "Ops",
        "Summary",
        "Complex",
        "matrixOps",
        "as.character",
        "as.data.frame",
        "as.environment",
        "as.matrix",
        "as.vector",
        "cbind",
        "labels",
        "print",
        "rbind",
        "rep",
        "seq",
        "seq.int",
        "plot",
        "sequence",
        "solve",
        "summary",
        "t",
    ];
    const UTILS: &[&str] = &["edit", "str"];
    const GRAPHICS: &[&str] = &[
        "contour", "hist", "identify", "image", "lines", "pairs", "points", "text",
    ];
    const STATS: &[&str] = &[
        "add1",
        "AIC",
        "anova",
        "biplot",
        "coef",
        "confint",
        "deviance",
        "df.residual",
        "drop1",
        "extractAIC",
        "fitted",
        "formula",
        "logLik",
        "model.frame",
        "model.matrix",
        "predict",
        "profile",
        "qqnorm",
        "residuals",
        "se.contrast",
        "terms",
        "update",
        "vcov",
    ];
    if BASE.contains(&generic) {
        Some("base")
    } else if UTILS.contains(&generic) {
        Some("utils")
    } else if GRAPHICS.contains(&generic) {
        Some("graphics")
    } else if STATS.contains(&generic) {
        Some("stats")
    } else {
        None
    }
}

fn ensure_base_s3_table(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) -> ValueId {
    let sym = interner.intern_symbol(".__S3MethodsTable__.");
    if let Some(binding) = env::lookup_in_frame(heap, base, sym)
        && matches!(
            heap.object(binding.value),
            Some(RObject::Environment { .. })
        )
    {
        return binding.value;
    }
    let table = env::new_environment(heap, base);
    let _ = env::define(heap, base, sym, table);
    table
}

fn character_matrix_rows(
    heap: &Heap,
    interner: &SymbolInterner,
    matrix: ValueId,
) -> Vec<Vec<String>> {
    let values = string_elements(heap, interner, matrix);
    let dims = r_core::attrib::get_attrib(heap, interner, matrix, "dim").and_then(|id| match heap
        .object(id)
    {
        Some(RObject::Integer(items)) if items.len() >= 2 => {
            Some((items[0] as usize, items[1] as usize))
        }
        _ => None,
    });
    let Some((rows, cols)) = dims else {
        return Vec::new();
    };
    if rows == 0 || cols == 0 || values.len() < rows * cols {
        return Vec::new();
    }
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| values[col * rows + row].clone())
                .collect()
        })
        .collect()
}

fn namespace_s3_table(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package_or_base: &str,
    base: ValueId,
) -> Option<ValueId> {
    if package_or_base == "base" {
        return Some(ensure_base_s3_table(heap, interner, base));
    }
    let runtime = heap.packages.namespace_runtime.get(package_or_base)?;
    if let Some(table) = runtime.s3methods_env {
        return Some(table);
    }
    let ns = heap
        .packages
        .package_registry
        .get(package_or_base)
        .copied()?;
    let table = env::new_environment(heap, base);
    let sym = interner.intern_symbol(".__S3MethodsTable__.");
    let _ = env::define(heap, ns, sym, table);
    if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package_or_base) {
        runtime.s3methods_env = Some(table);
    }
    Some(table)
}

/// Populate S3 method tables from the baked registration matrix. Method
/// bindings copy the registering namespace's lazy binding intact — the same
/// call-by-need object shape GNU's delayedAssign wrapper produces — while
/// generic-home placement follows the known-generic table and closure-home
/// rule closely enough for the baked base packages.
fn populate_s3_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    asset: &PackageAsset,
    base: ValueId,
) {
    let Some(namespace) = heap.packages.package_registry.get(package).copied() else {
        return;
    };
    let Some(matrix) = decode_metadata_asset(heap, interner, asset.s3methods, namespace) else {
        return;
    };
    if let Some(info) =
        env::lookup_in_frame(heap, namespace, interner.intern_symbol(".__NAMESPACE__."))
    {
        let _ = env::define(
            heap,
            info.value,
            interner.intern_symbol("S3methods"),
            matrix,
        );
    }
    let rows = character_matrix_rows(heap, interner, matrix);
    for row in rows {
        if row.len() < 3 {
            continue;
        }
        let generic = row[0].clone();
        let class = row[1].clone();
        let mut method = row[2].clone();
        if method == "\0NA" || method.is_empty() {
            method = format!("{generic}.{class}");
        }
        // Registration is delayed when column four names a package. The
        // baked set does not need inter-package delayed registration yet;
        // those rows belong to a later namespace-loader wave.
        if row
            .get(3)
            .is_some_and(|pkg| pkg != "\0NA" && !pkg.is_empty())
        {
            continue;
        }
        let home = known_s3_generic_home(&generic)
            .map(str::to_string)
            .unwrap_or_else(|| {
                let generic_sym = interner.intern_symbol(&generic);
                if env::lookup_in_frame(heap, namespace, generic_sym).is_some() {
                    package.to_string()
                } else if let Some((owner, _)) = env::lookup(heap, namespace, generic_sym) {
                    // The owner environment already encodes the import provider;
                    // use it directly rather than forcing the generic during
                    // registration. Preserving call-by-need here is semantically
                    // important: bootstrap must not materialize arbitrary package
                    // bytecode graphs merely to build S3 tables.
                    heap.packages
                        .namespace_runtime
                        .iter()
                        .find_map(|(name, runtime)| {
                            (runtime.imports_env == Some(owner)).then(|| name.clone())
                        })
                        .unwrap_or_else(|| "base".to_string())
                } else {
                    "base".to_string()
                }
            });
        let Some(table) = namespace_s3_table(heap, interner, &home, base) else {
            continue;
        };
        let method_sym = interner.intern_symbol(&method);
        let Some((_, method_binding)) = env::lookup(heap, namespace, method_sym) else {
            continue;
        };
        let table_sym = interner.intern_symbol(&format!("{generic}.{class}"));
        let _ = env::define(heap, table, table_sym, method_binding.value);
    }
}

/// Build the separate search-path attachment environment. GNU copies the
/// namespace binding selected through the exports indirection; copying the
/// binding object preserves lazy-load call-by-need exactly rather than
/// forcing package population at attach time.
fn build_attached_package_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    base: ValueId,
) -> Option<ValueId> {
    let (namespace, exports_env) = {
        let runtime = heap.packages.namespace_runtime.get(package)?;
        (
            heap.packages.package_registry.get(package).copied()?,
            runtime.exports_env?,
        )
    };
    let attached = env::new_environment(heap, base);
    name_package_attachment(heap, interner, attached, namespace, package);
    for alias_sym in env::frame_symbols(heap, exports_env) {
        let alias = interner.symbol_name(alias_sym).to_string();
        let Some(indirection_binding) = env::lookup_in_frame(heap, exports_env, alias_sym) else {
            continue;
        };
        let target = string_elements(heap, interner, indirection_binding.value)
            .into_iter()
            .next()
            .unwrap_or_else(|| alias.clone());
        let target_sym = interner.intern_symbol(&target);
        if let Some(binding) = env::lookup_in_frame(heap, namespace, target_sym) {
            let _ = env::define(heap, attached, alias_sym, binding.value);
        }
    }
    if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package) {
        runtime.attached_env = Some(attached);
    }
    Some(attached)
}

/// Seal the namespace lattice exactly as GNU does once loading finishes:
/// namespace frames, imports frames, attached package environments, and the
/// two base environments are environment-locked with every existing binding
/// locked. Exports indirection frames, S3 method tables, namespace metadata,
/// and lazydata frames deliberately remain unlocked.
pub fn seal_namespace_environments(heap: &mut Heap, base: ValueId) {
    let mut targets: Vec<ValueId> = heap.packages.package_registry.values().copied().collect();
    targets.push(base);
    if let Some(base_namespace) = heap.packages.base_namespace_id {
        targets.push(base_namespace);
    }
    for runtime in heap.packages.namespace_runtime.values() {
        targets.extend(runtime.imports_env);
        targets.extend(runtime.attached_env);
    }
    targets.sort();
    targets.dedup();
    for target in targets {
        let _ = env::lock_all_bindings(heap, target);
        let _ = env::lock_environment(heap, target);
    }
}

/// Refresh attachment bindings after bootstrap's package overlays. Package
/// namespaces are now the primary definition source: exported bindings copy
/// from the namespace regardless of whether the value is a rehomed fragment,
/// primitive backing object, or genuine lazy-load promise. Fragment overlays
/// and primitive backing are installed before this refresh, so only entries
/// whose bytecode/native implementation is not yet converted remain lazy.
pub fn refresh_attached_package_environments(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _base: ValueId,
) {
    for asset in PACKAGE_ASSETS {
        let Some((namespace, exports_env, attached)) = heap
            .packages
            .namespace_runtime
            .get(asset.name)
            .and_then(|runtime| {
                Some((
                    heap.packages.package_registry.get(asset.name).copied()?,
                    runtime.exports_env?,
                    runtime.attached_env?,
                ))
            })
        else {
            continue;
        };
        for alias_sym in env::frame_symbols(heap, exports_env) {
            let Some(indirection_binding) = env::lookup_in_frame(heap, exports_env, alias_sym)
            else {
                continue;
            };
            let alias = interner.symbol_name(alias_sym).to_string();
            let target = string_elements(heap, interner, indirection_binding.value)
                .into_iter()
                .next()
                .unwrap_or_else(|| alias.clone());
            let target_sym = interner.intern_symbol(&target);
            let Some(namespace_binding) = env::lookup_in_frame(heap, namespace, target_sym)
                .or_else(|| env::lookup(heap, namespace, target_sym).map(|(_, b)| b))
            else {
                continue;
            };
            // Rehoming makes the namespace object the primary definition
            // source exactly as GNU: fragment overlays and primitive backing
            // have already replaced the entries whose lazy bytecode bodies
            // still need conversion, while every remaining export keeps its
            // genuine lazy-load promise through the attachment copy.
            let _ = env::define(heap, attached, alias_sym, namespace_binding.value);
        }
    }
}

/// Link already implemented primitive backing objects into the package
/// namespaces whose lazy inventories own those names. The primitive registry
/// and base bindings remain intact in this transitional step; the important
/// namespace consequence is that package-internal lookup finds the working
/// implementation before the baked lazy placeholder for native-backed
/// entry points such as complete.cases.
pub fn link_primitive_namespace_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) {
    for (package, names) in crate::primitive_rehoming::OWNERS
        .iter()
        .chain(crate::primitive_rehoming::NATIVE_INTERNAL_OWNERS.iter())
    {
        let Some(namespace) = heap.packages.package_registry.get(*package).copied() else {
            continue;
        };
        for name in *names {
            // Retain GNU's lazy closures for method dispatch, layout and
            // per-column style, type and coordinate recycling.
            if matches!(
                *name,
                "loess" | "predict" | "stripchart" | "matplot" | "barplot" | "methods" | "text"
            ) {
                continue;
            }
            let sym = interner.intern_symbol(name);
            if let Some(binding) = env::lookup_in_frame(heap, base, sym) {
                // The lazy database owns the hist generic. Its default method
                // uses the native histogram implementation for data and plotting.
                let target = if *package == "graphics" && *name == "hist" {
                    interner.intern_symbol("hist.default")
                } else {
                    sym
                };
                let _ = env::define(heap, namespace, target, binding.value);
            }
        }
    }
}

/// Re-resolve package imports after compatibility fragments and primitive
/// backing objects have replaced the initial lazy bindings. Namespace
/// initialization copies imports early by design so cyclic references can
/// form; without this second pass package-internal lookup retains stale lazy
/// provider promises even when a working rehomed implementation now exists.
pub fn refresh_package_imports(heap: &mut Heap, interner: &mut SymbolInterner) {
    for asset in PACKAGE_ASSETS {
        populate_imports_environment(heap, interner, asset.name);
    }
}

/// Register the base namespace's R-level S3 methods exactly as
/// baseloader.R's `.S3_methods_table` walk arranges. Base has no lazy-load
/// database in the pure world, so the rows whose method closures come from
/// compatibility fragments install explicitly after those fragments load.
fn populate_base_rlevel_s3_methods(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) {
    let home = heap.packages.base_namespace_id.unwrap_or(base);
    let table = ensure_base_s3_table(heap, interner, home);
    for method in [
        "anyDuplicated.array",
        "anyDuplicated.data.frame",
        "anyDuplicated.default",
        "anyDuplicated.matrix",
        "duplicated.array",
        "duplicated.data.frame",
        "duplicated.default",
        "duplicated.matrix",
        "unique.data.frame",
        "unique.default",
        "is.na.data.frame",
        "subset.data.frame",
        "subset.default",
        "subset.matrix",
        "with.default",
        "conditionCall.condition",
        "conditionMessage.condition",
        "as.character.condition",
        "as.character.default",
        "as.character.factor",
        "summary.default",
        "as.character.error",
        "print.condition",
        "pretty.default",
    ] {
        let sym = interner.intern_symbol(method);
        if let Some(binding) = env::lookup_in_frame(heap, home, sym) {
            let _ = env::define(heap, table, sym, binding.value);
        }
    }
    populate_base_s3_methods_matrix(heap, interner, base, home, table);
}

fn split_s3_method_name(name: &str) -> Option<(&str, &str)> {
    const MULTI_DOT_GENERICS: &[&str] = &[
        "all.equal",
        "as.Date",
        "as.POSIXct",
        "as.POSIXlt",
        "as.character",
        "as.complex",
        "as.data.frame",
        "as.difftime",
        "as.double",
        "as.environment",
        "as.expression",
        "as.factor",
        "as.function",
        "as.integer",
        "as.list",
        "as.logical",
        "as.matrix",
        "as.numeric",
        "as.ordered",
        "as.qr",
        "as.raw",
        "as.single",
        "as.table",
        "as.vector",
        "format.info",
        "is.finite",
        "is.infinite",
        "is.na",
        "is.na<-",
        "is.nan",
        "is.numeric",
        "row.names",
        "row.names<-",
        "seq.int",
        "sys.status",
    ];
    for generic in MULTI_DOT_GENERICS {
        if let Some(rest) = name.strip_prefix(generic)
            && let Some(cls) = rest.strip_prefix('.')
            && !cls.is_empty()
        {
            return Some((generic, cls));
        }
    }
    let idx = name.find('.')?;
    let (generic, rest) = name.split_at(idx);
    let cls = &rest[1..];
    if generic.is_empty() || cls.is_empty() {
        return None;
    }
    Some((generic, cls))
}

fn populate_base_s3_methods_matrix(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    home: ValueId,
    table: ValueId,
) {
    let mut rows: Vec<(String, String)> = env::frame_symbols(heap, table)
        .into_iter()
        .filter_map(|sym| {
            let name = interner.symbol_name(sym);
            let (g, c) = split_s3_method_name(name)?;
            Some((g.to_owned(), c.to_owned()))
        })
        .collect();
    rows.sort();
    rows.dedup();
    let nrows = rows.len();
    let mut cells = Vec::with_capacity(nrows * 2);
    for (g, _) in &rows {
        cells.push(interner.intern_string(g));
    }
    for (_, c) in &rows {
        cells.push(interner.intern_string(c));
    }
    let roots = heap.eval.eval_roots.frame();
    let mat = roots.protect(heap.alloc(RObject::String(cells)));
    let dim_val = roots.protect(heap.alloc(RObject::Integer(vec![nrows as i32, 2])));
    let col_names = roots.protect(heap.alloc(RObject::String(vec![
        interner.intern_string("generic"),
        interner.intern_string("class"),
    ])));
    let dimnames_val = roots.protect(heap.alloc(RObject::List(vec![ValueId::NIL, col_names])));
    let dimnames_sym = interner.intern_symbol("dimnames");
    let dimnames_tag = roots.protect(heap.alloc(RObject::Symbol {
        name: dimnames_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let tail = roots.protect(heap.alloc(RObject::Pairlist {
        car: dimnames_val,
        cdr: ValueId::NIL,
        tag: dimnames_tag,
    }));
    let dim_sym = interner.intern_symbol("dim");
    let dim_tag = roots.protect(heap.alloc(RObject::Symbol {
        name: dim_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let chain = heap.alloc(RObject::Pairlist {
        car: dim_val,
        cdr: tail,
        tag: dim_tag,
    });
    if let Some(slot) = heap.get_mut(mat) {
        slot.attrib = chain;
    }
    let table_sym = interner.intern_symbol(".S3_methods_table");
    let _ = env::define(heap, base, table_sym, mat);
    if home != base {
        let _ = env::define(heap, home, table_sym, mat);
    }
}

/// Re-apply baked S3 registration after bootstrap's compatibility fragments
/// have overwritten their namespace bindings. Initial registration must copy
/// lazy bindings because package code is not yet overlaid; this second pass
/// preserves exactly the same table ownership while making rehomed fragment
/// methods the objects dispatch actually reaches.
pub fn refresh_s3_method_tables(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) {
    for asset in PACKAGE_ASSETS {
        populate_s3_methods(heap, interner, asset.name, asset, base);
    }
    populate_base_rlevel_s3_methods(heap, interner, base);
}

/// Remove package-owned primitive backing bindings from the flat base frame
/// after every namespace, fragment, wrapper, S3 table, and attachment copy
/// has been initialized. The object identities remain live in their owning
/// namespaces and in the primitive registry; only the incorrect baseenv
/// ownership disappears, matching GNU's package lattice.
pub fn remove_rehomed_primitive_base_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) {
    for (_, names) in crate::primitive_rehoming::OWNERS
        .iter()
        .chain(crate::primitive_rehoming::NATIVE_INTERNAL_OWNERS.iter())
    {
        for name in *names {
            let sym = interner.intern_symbol(name);
            let _ = env::remove(heap, base, sym);
            // package:base and the base namespace mirror one another's
            // ownership surface in GNU. Rehomed package primitives belong
            // to neither, even though the boot-time primitive table seeds
            // both frames before ownership is applied.
            if let Some(base_namespace) = heap.packages.base_namespace_id {
                let _ = env::remove(heap, base_namespace, sym);
            }
        }
    }
}

/// Initialize every baked package namespace from its lazy database. This
/// preserves the existing registry surface while replacing hollow export
/// shells with GNU's namespace object lattice: namespace → imports → base,
/// metadata/reference environments, lazy variable promises, exports
/// indirection, S3 tables, and a separate attachable exports-copy
/// environment.
pub fn initialize_baked_package_namespaces(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) {
    // Pass 1: create namespace and imports frames and decode inventories.
    // Registration precedes decoding so T_NAMESPACE references resolve even
    // when one package's graph mentions another package.
    for asset in PACKAGE_ASSETS {
        let imports = env::new_environment(heap, base);
        name_environment(heap, interner, imports, &format!("imports:{}", asset.name));
        let namespace = env::new_environment(heap, imports);
        heap.register_loaded_namespace(asset.name, namespace);
        let Some((variables, references, _compressed)) =
            decode_index_inventory(heap, interner, asset.index, namespace)
        else {
            continue;
        };
        heap.packages.namespace_runtime.insert(
            asset.name.to_string(),
            r_core::heap::NamespaceRuntime {
                namespace_env: Some(namespace),
                imports_env: Some(imports),
                variables,
                references,
                ..Default::default()
            },
        );
    }

    // Pass 2: preallocate every persistent environment placeholder. Decode
    // resolvers can therefore be pure lookups across arbitrary reference
    // cycles, exactly the non-reentrant heap discipline documented in RBG1.
    let reference_keys: Vec<(String, Vec<String>)> = PACKAGE_ASSETS
        .iter()
        .filter_map(|asset| {
            heap.packages
                .namespace_runtime
                .get(asset.name)
                .map(|runtime| {
                    (
                        asset.name.to_string(),
                        runtime.references.keys().cloned().collect(),
                    )
                })
        })
        .collect();
    for (package, keys) in reference_keys {
        for key in keys {
            let placeholder = env::new_environment(heap, ValueId::EMPTY_ENV);
            if let Some(runtime) = heap.packages.namespace_runtime.get_mut(&package) {
                runtime.reference_envs.insert(key, placeholder);
            }
        }
    }

    // Pass 3: install variable bindings. Namespace metadata and the methods
    // table are persistent environments and bind eagerly; every ordinary
    // variable receives the hidden fetch promise.
    let promise_roots = heap.eval.eval_roots.frame();
    let loader = promise_roots
        .protect(heap.alloc(RObject::Primitive(crate::primitives::LAZY_PACKAGE_VARIABLE)));
    for asset in PACKAGE_ASSETS {
        let Some(namespace) = heap.packages.package_registry.get(asset.name).copied() else {
            continue;
        };
        let variable_names: Vec<String> = heap
            .packages
            .namespace_runtime
            .get(asset.name)
            .map(|runtime| runtime.variables.keys().cloned().collect())
            .unwrap_or_default();
        // The metadata environment key is package-specific — stats uses
        // env::1 while methods uses another persistent reference — so decode
        // the .__NAMESPACE__. variable itself rather than guessing a key.
        let metadata_env = load_package_variable(heap, interner, asset.name, ".__NAMESPACE__.")
            .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })));
        let package = heap.alloc(RObject::String(vec![interner.intern_string(asset.name)]));
        for name in variable_names {
            let sym = interner.intern_symbol(&name);
            if name == ".__NAMESPACE__."
                && let Some(metadata) = metadata_env
            {
                let _ = env::define(heap, namespace, sym, metadata);
                continue;
            }
            let promise = lazy_variable_promise(heap, interner, loader, package, &name, namespace);
            let _ = env::define(heap, namespace, sym, promise);
        }
        if let Some(metadata) = metadata_env {
            let path = builtin_package_path(heap, interner, asset.name);
            let _ = env::define(heap, metadata, interner.intern_symbol("path"), path);
            let exports_sym = interner.intern_symbol("exports");
            let lazydata_sym = interner.intern_symbol("lazydata");
            let exports = env::lookup_in_frame(heap, metadata, exports_sym)
                .map(|binding| binding.value)
                .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
                .unwrap_or_else(|| env::new_environment(heap, base));
            let lazydata = env::lookup_in_frame(heap, metadata, lazydata_sym)
                .map(|binding| binding.value)
                .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
                .unwrap_or_else(|| env::new_environment(heap, base));
            if let Some(runtime) = heap.packages.namespace_runtime.get_mut(asset.name) {
                runtime.exports_env = Some(exports);
                runtime.lazydata_env = Some(lazydata);
            }
        }
        // The methods-table variable is a tiny persistent-reference record;
        // loading it now identifies the table without forcing package code.
        if let Some(table) =
            load_package_variable(heap, interner, asset.name, ".__S3MethodsTable__.")
            && matches!(heap.object(table), Some(RObject::Environment { .. }))
        {
            let sym = interner.intern_symbol(".__S3MethodsTable__.");
            let _ = env::define(heap, namespace, sym, table);
            if let Some(runtime) = heap.packages.namespace_runtime.get_mut(asset.name) {
                runtime.s3methods_env = Some(table);
            }
        }
    }

    // Pass 4: metadata environments and registration side environments.
    // Every namespace promise exists before import copying, so provider
    // bindings can be copied without forcing them.
    // Export indirections must exist in every dependency before any
    // consumer resolves imports. GNU loads providers before dependent
    // namespaces; with the baked dependency-closure already registered,
    // the two-pass arrangement preserves that dependency order without
    // forcing lazy bindings.
    for asset in PACKAGE_ASSETS {
        populate_exports_environment(heap, interner, asset.name, asset);
    }
    for asset in PACKAGE_ASSETS {
        populate_imports_environment(heap, interner, asset.name);
    }
    for asset in PACKAGE_ASSETS {
        populate_s3_methods(heap, interner, asset.name, asset, base);
        let _ = build_attached_package_environment(heap, interner, asset.name, base);
    }
}

/// Load the bundled grid closures on first use. Publish the namespace only
/// after every binding has been installed, so a failed load is retryable.
pub(crate) fn load_grid_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> r_core::eval::EvalResult {
    use r_core::eval::{EvalError, eval};
    let base = heap.packages.base_namespace_id.unwrap_or(ValueId::BASE_ENV);
    let roots = heap.eval.eval_roots.frame();
    let ns = roots.protect(env::new_environment(heap, base));
    for source in [
        include_str!("assets/grid/grid.R"),
        include_str!("assets/grid/metrics.R"),
        include_str!("assets/grid/just.R"),
        include_str!("assets/grid/shapes.R"),
        include_str!("assets/grid/trees.R"),
        include_str!("assets/grid/viewports.R"),
        include_str!("assets/grid/compositing.R"),
    ] {
        let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
            .map_err(|err| EvalError::Condition(format!("parsing grid: {err}")))?;
        for &expr in &expressions {
            roots.protect(expr);
        }
        for expr in expressions {
            eval(heap, interner, expr, ns)?;
        }
    }
    let exports = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for name in [
        "unit",
        "is.unit",
        "gpar",
        "is.gpar",
        "grob",
        "is.grob",
        "grid.newpage",
        "grid.draw",
        "grid.pretty",
        "get.gpar",
        "convertUnit",
        "convertX",
        "convertY",
        "convertWidth",
        "convertHeight",
        "current.rotation",
        "current.transform",
        "deviceLoc",
        "deviceDim",
        "print.unit",
        "as.character.unit",
        "print.gpar",
        "stringWidth",
        "stringHeight",
        "grobWidth",
        "grobHeight",
        "circleGrob",
        "grid.circle",
        "rectGrob",
        "textGrob",
        "grid.rect",
        "grid.text",
        "viewport",
        "pushViewport",
        "popViewport",
        "vpPath",
        "upViewport",
        "downViewport",
        "seekViewport",
        "grid.layout",
        "gList",
        "gTree",
        "grobTree",
        "gPath",
        "getGrob",
        "editGrob",
        "editDetails",
        // Unit algebra, metrics, arrows, and display-list/S3 hooks
        "unitType",
        "unit.c",
        "unit.rep",
        "unit.length",
        "unit.pmin",
        "unit.pmax",
        "unit.psum",
        "absolute.size",
        "convertNative",
        "grid.convert",
        "grid.convertX",
        "grid.convertY",
        "grid.convertWidth",
        "grid.convertHeight",
        "arrow",
        "grid.display.list",
        "engine.display.list",
        "grid.DLapply",
        "grid.refresh",
        "drawDetails",
        "draw.details",
        "preDrawDetails",
        "postDrawDetails",
        "validDetails",
        "widthDetails",
        "heightDetails",
        "ascentDetails",
        "descentDetails",
        "xDetails",
        "yDetails",
        "makeContent",
        "makeContext",
        "forceGrob",
        "grid.force",
        "grid.revert",
        "stringAscent",
        "stringDescent",
        "grobAscent",
        "grobDescent",
        "grobX",
        "grobY",
        "calcStringMetric",
        "isClosed",
        "arcCurvature",
        "resolveRasterSize",
        "gridCoords",
        "emptyCoords",
        "isEmptyCoords",
        "gridGrobCoords",
        "emptyGrobCoords",
        "gridGTreeCoords",
        "emptyGTreeCoords",
        "grobCoords",
        "grobPoints",
        // Shapes, primitives, axes, frames, and legends
        "nullGrob",
        "grid.null",
        "linesGrob",
        "grid.lines",
        "polylineGrob",
        "grid.polyline",
        "segmentsGrob",
        "grid.segments",
        "polygonGrob",
        "grid.polygon",
        "pathGrob",
        "grid.path",
        "pointsGrob",
        "grid.points",
        "roundrectGrob",
        "grid.roundrect",
        "moveToGrob",
        "grid.move.to",
        "lineToGrob",
        "grid.line.to",
        "clipGrob",
        "grid.clip",
        "arrowsGrob",
        "grid.arrows",
        "bezierGrob",
        "grid.bezier",
        "curveGrob",
        "grid.curve",
        "xsplineGrob",
        "grid.xspline",
        "rasterGrob",
        "grid.raster",
        "functionGrob",
        "grid.function",
        "recordGrob",
        "grid.record",
        "delayGrob",
        "grid.delay",
        "grid.grob",
        "grid.copy",
        "grid.collection",
        "grid.abline",
        "grid.grill",
        "xaxisGrob",
        "grid.xaxis",
        "yaxisGrob",
        "grid.yaxis",
        "frameGrob",
        "grid.frame",
        "placeGrob",
        "grid.place",
        "packGrob",
        "grid.pack",
        "legendGrob",
        "grid.legend",
        // Grob trees, editing, and listings
        "grobName",
        "childNames",
        "setChildren",
        "addGrob",
        "removeGrob",
        "setGrob",
        "reorderGrob",
        "gEdit",
        "gEditList",
        "applyEdit",
        "applyEdits",
        "getNames",
        "grid.get",
        "grid.edit",
        "grid.gedit",
        "grid.gget",
        "grid.add",
        "grid.remove",
        "grid.gremove",
        "grid.set",
        "grid.reorder",
        "grid.grep",
        "nestedListing",
        "pathListing",
        "grobPathListing",
        "grid.ls",
        "grid.grab",
        "grid.grabExpr",
        // Viewports, layouts, and justification helpers
        "vpList",
        "vpStack",
        "vpTree",
        "plotViewport",
        "dataViewport",
        "current.vpPath",
        "current.viewport",
        "current.vpTree",
        "current.parent",
        "depth",
        "explode",
        "editViewport",
        "viewport.layout",
        "viewport.transform",
        "layout.widths",
        "layout.heights",
        "layoutRegion",
        "push.viewport",
        "pop.viewport",
        "showViewport",
        "grid.show.viewport",
        "grid.show.layout",
        "valid.just",
        "resolveHJust",
        "resolveVJust",
        // Compositing, gradients, patterns, masks, paths, transforms, glyphs, curves, and demos
        "as.mask",
        "as.path",
        "linearGradient",
        "radialGradient",
        "pattern",
        "strokeGrob",
        "grid.stroke",
        "fillGrob",
        "grid.fill",
        "fillStrokeGrob",
        "grid.fillStroke",
        "groupGrob",
        "grid.group",
        "defineGrob",
        "grid.define",
        "useGrob",
        "grid.use",
        "groupTranslate",
        "groupScale",
        "groupRotate",
        "groupShear",
        "groupFlip",
        "defnTranslate",
        "defnScale",
        "defnRotate",
        "useTranslate",
        "useScale",
        "useRotate",
        "viewportTranslate",
        "viewportScale",
        "viewportRotate",
        "viewportTransform",
        "glyphGrob",
        "grid.glyph",
        "bezierPoints",
        "xsplinePoints",
        "grid.cap",
        "grid.locator",
        "showGrob",
        "grid.strip",
        "grid.panel",
        "grid.multipanel",
        "grid.plot.and.legend",
        "layout.torture",
    ] {
        let sym = interner.intern_symbol(name);
        if env::lookup_in_frame(heap, ns, sym).is_none() {
            return Err(EvalError::Condition(format!("missing grid export '{name}'")).into());
        }
        let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        env::define(heap, exports, sym, target)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
    }
    let s3_table = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for method in [
        "Ops.unit",
        "[.unit",
        "as.character.unit",
        "print.unit",
        "print.gpar",
        "fillGrob.grob",
        "fillGrob.GridPath",
        "strokeGrob.grob",
        "strokeGrob.GridPath",
        "fillStrokeGrob.grob",
        "fillStrokeGrob.GridPath",
        "labelGrob.grob",
        "labelGrob.gTree",
        "drawDetails.grob",
        "preDrawDetails.grob",
        "postDrawDetails.grob",
        "validDetails.grob",
        "widthDetails.grob",
        "heightDetails.grob",
        "ascentDetails.grob",
        "descentDetails.grob",
        "xDetails.grob",
        "yDetails.grob",
        "makeContent.grob",
        "makeContext.grob",
        "depth.viewport",
        "depth.vpPath",
        "depth.vpList",
        "depth.vpStack",
        "depth.vpTree",
        "explode.character",
        "explode.path",
    ] {
        let sym = interner.intern_symbol(method);
        if let Some(binding) = env::lookup_in_frame(heap, ns, sym) {
            let _ = env::define(heap, s3_table, sym, binding.value);
        }
    }
    let s3_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let _ = env::define(heap, ns, s3_sym, s3_table);
    for frame in [exports, ns] {
        env::lock_all_bindings(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
        env::lock_environment(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("grid".to_owned())
        .or_default();
    runtime.rebuild_on_unload = true;
    runtime.namespace_env = Some(ns);
    runtime.exports_env = Some(exports);
    heap.register_loaded_namespace("grid", ns);
    Ok(ns)
}

/// Load the bundled sequential `parallel` namespace on first use.
pub(crate) fn load_parallel_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> r_core::eval::EvalResult {
    use r_core::eval::{EvalError, eval};
    if let Some(ns) = heap
        .packages
        .namespace_runtime
        .get("parallel")
        .and_then(|runtime| runtime.namespace_env)
    {
        heap.register_loaded_namespace("parallel", ns);
        return Ok(ns);
    }
    let base = heap.packages.base_namespace_id.unwrap_or(ValueId::BASE_ENV);
    let roots = heap.eval.eval_roots.frame();
    let ns = roots.protect(env::new_environment(heap, base));
    let source = include_str!("assets/parallel/parallel.R");
    let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|err| EvalError::Condition(format!("parsing parallel: {err}")))?;
    for &expr in &expressions {
        roots.protect(expr);
    }
    for expr in expressions {
        eval(heap, interner, expr, ns)?;
    }
    let exports = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for name in [
        "closeNode",
        "clusterApply",
        "clusterApplyLB",
        "clusterCall",
        "clusterEvalQ",
        "clusterExport",
        "clusterMap",
        "clusterSetRNGStream",
        "clusterSplit",
        "detectCores",
        "getDefaultCluster",
        "makeCluster",
        "makeForkCluster",
        "makePSOCKcluster",
        "mc.reset.stream",
        "mcMap",
        "mcaffinity",
        "mccollect",
        "mclapply",
        "mcmapply",
        "mcparallel",
        "nextRNGStream",
        "nextRNGSubStream",
        "parApply",
        "parCapply",
        "parLapply",
        "parLapplyLB",
        "parRapply",
        "parSapply",
        "parSapplyLB",
        "pvec",
        "recvData",
        "recvOneData",
        "registerClusterType",
        "sendData",
        "setDefaultCluster",
        "splitIndices",
        "stopCluster",
    ] {
        let sym = interner.intern_symbol(name);
        if env::lookup_in_frame(heap, ns, sym).is_none() {
            return Err(EvalError::Condition(format!("missing parallel export '{name}'")).into());
        }
        let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        env::define(heap, exports, sym, target)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
    }
    for frame in [exports, ns] {
        env::lock_all_bindings(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
        env::lock_environment(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("parallel".to_owned())
        .or_default();
    runtime.rebuild_on_unload = true;
    runtime.namespace_env = Some(ns);
    runtime.exports_env = Some(exports);
    heap.register_loaded_namespace("parallel", ns);
    Ok(ns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_inventory_matches_gnu_registration_counts() {
        let expected = [
            ("stats", 11, 184, 14, 15),
            ("utils", 0, 15, 0, 25),
            ("graphics", 0, 4, 0, 33),
            ("grDevices", 0, 20, 0, 32),
            ("methods", 0, 26, 0, 0),
            ("tools", 1, 19, 0, 2),
        ];
        for (package, c, call, fortran, external) in expected {
            let entries = crate::native_inventory::native_inventory_for_package(package);
            let count = |interface| {
                entries
                    .iter()
                    .filter(|entry| entry.interface == interface)
                    .count()
            };
            assert_eq!(
                (
                    count("C"),
                    count("Call"),
                    count("Fortran"),
                    count("External")
                ),
                (c, call, fortran, external),
                "{package}"
            );
        }
        assert!(
            crate::native_inventory::native_inventory_for_package("stats")
                .iter()
                .any(|entry| entry.binding == "C_pacf1"
                    && entry.symbol == "pacf1"
                    && entry.arity == 2)
        );
        assert!(
            crate::native_inventory::native_inventory_for_package("stats")
                .iter()
                .any(|entry| entry.binding == "C_stl"
                    && entry.symbol == "stl"
                    && entry.interface == "Fortran"
                    && entry.arity == 17)
        );
    }

    #[test]
    fn stats_index_inventory_and_first_record_decode_container() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let asset = asset_for_package("stats").expect("stats asset");
        let (variables, references, compressed) =
            decode_index_inventory(&mut heap, &mut interner, asset.index, ValueId::NIL)
                .expect("stats index decodes");
        assert_eq!(variables.len(), 1002);
        assert_eq!(references.len(), 4);
        assert!(compressed);
        assert_eq!(variables.get(".Diag").copied(), Some((0, 1489)));
        assert!(variables.contains_key("acf"));
        assert!(references.contains_key("env::1"));
        let (offset, size) = variables[".Diag"];
        let record = inflate_package_record(asset.database, offset, size)
            .expect("first stats record inflates");
        assert!(record.starts_with(b"RBG1"));
    }

    #[test]
    fn stats_bindings_begin_lazy_and_metadata_is_persistent_identity() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let _global = crate::session::bootstrap_env(&mut heap, &mut interner);
        let ns = heap.packages.package_registry["stats"];
        let acf = interner.intern_symbol("acf");
        let binding = env::lookup_in_frame(&heap, ns, acf).expect("acf binding");
        assert!(matches!(
            heap.object(binding.value),
            Some(RObject::Promise { .. })
        ));
        let metadata_sym = interner.intern_symbol(".__NAMESPACE__.");
        let metadata = env::lookup_in_frame(&heap, ns, metadata_sym)
            .expect("metadata binding")
            .value;
        let runtime = heap
            .packages
            .namespace_runtime
            .get("stats")
            .expect("stats runtime");
        assert!(runtime.reference_envs.values().any(|env| *env == metadata));
        assert_ne!(runtime.attached_env, Some(ns));
        assert_eq!(runtime.variables.len(), 1002);
        assert_eq!(runtime.references.len(), 4);

        // GNU's import lattice exactly: the base namespace is distinct
        // from package:base, imports descend into it, and re-exported base
        // objects such as graphics' plot are visible through inheritance.
        let global = heap.packages.global_env_id.expect("global");
        let base = heap.packages.base_env_id.expect("baseenv");
        let base_ns = heap.packages.package_registry["base"];
        assert_ne!(base_ns, base);
        assert_eq!(env::enclosure_of(&heap, base_ns), Some(global));
        assert_eq!(env::enclosure_of(&heap, base), Some(ValueId::EMPTY_ENV));
        let stats_imports = env::enclosure_of(&heap, ns).expect("stats imports parent");
        assert_eq!(env::enclosure_of(&heap, stats_imports), Some(base_ns));
        let imported = env::frame_symbols(&heap, stats_imports)
            .into_iter()
            .map(|sym| interner.symbol_name(sym).to_string())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(imported.len(), 107);
        for required in [
            "plot",
            ".checkHT",
            "box",
            "dev.cur",
            "head",
            "tail",
            "modifyList",
        ] {
            assert!(
                imported.contains(required),
                "missing stats import {required}"
            );
        }
        let graphics = heap.packages.package_registry["graphics"];
        let graphics_imports = env::enclosure_of(&heap, graphics).expect("graphics imports parent");
        assert_eq!(env::frame_symbols(&heap, graphics_imports).len(), 137);
        let stats4 = heap.packages.namespace_runtime["stats4"]
            .namespace_env
            .expect("dormant stats4 namespace");
        let stats4_imports = env::enclosure_of(&heap, stats4).expect("stats4 imports parent");
        assert_eq!(env::frame_symbols(&heap, stats4_imports).len(), 30);

        // GNU seals namespaces, imports, attachments, and both base
        // environments, bindings included; exports and S3 tables stay open.
        assert!(env::is_locked(&heap, ns));
        assert!(env::is_locked(&heap, stats_imports));
        assert!(env::is_locked(&heap, base));
        assert!(env::is_locked(&heap, base_ns));
        let median = interner.intern_symbol("median");
        assert!(env::binding_is_locked(&heap, ns, median));
        let plot = interner.intern_symbol("plot");
        assert!(env::binding_is_locked(&heap, stats_imports, plot));
        let exports = heap.packages.namespace_runtime["stats"]
            .exports_env
            .expect("stats exports");
        assert!(!env::is_locked(&heap, exports));
        let s3 = heap.packages.namespace_runtime["stats"]
            .s3methods_env
            .expect("stats s3 table");
        assert!(!env::is_locked(&heap, s3));
    }

    #[test]
    fn methods_attachment_is_separate_exports_copy() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let _global = crate::session::bootstrap_env(&mut heap, &mut interner);
        let ns = heap.packages.package_registry["methods"];
        let runtime = heap
            .packages
            .namespace_runtime
            .get("methods")
            .expect("methods runtime");
        eprintln!(
            "attached {:?} ns {:?} exports {:?} len runtime",
            runtime.attached_env, ns, runtime.exports_env
        );
        assert!(runtime.attached_env.is_some());
        assert_ne!(runtime.attached_env, Some(ns));
    }

    #[test]
    fn every_baked_inventory_offsets_inside_database() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        for asset in PACKAGE_ASSETS {
            let (variables, references, _) =
                decode_index_inventory(&mut heap, &mut interner, asset.index, ValueId::NIL)
                    .unwrap_or_else(|| panic!("{} index decodes", asset.name));
            assert!(!variables.is_empty(), "{} variables", asset.name);
            for (kind, inventory) in [("variable", &variables), ("reference", &references)] {
                for (name, (offset, size)) in inventory {
                    let end = (*offset as usize).checked_add(*size as usize);
                    assert!(
                        end.is_some_and(|end| end <= asset.database.len()),
                        "{} {} {name} offset {offset} size {size} beyond {}",
                        asset.name,
                        kind,
                        asset.database.len()
                    );
                }
            }
        }
    }
}
