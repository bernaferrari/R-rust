//! GNU lazy-load database reading for installed binary packages.
//!
//! The container is exactly GNU's lazyload arrangement: a gzip-wrapped
//! serialization stream in `.rdx` carrying `variables`, `references` and the
//! compression integer, then independently seekable records in `.rdb`. Every
//! record plaintext is one ordinary GNU serialization stream; environments
//! inside it cross as PERSISTSXP names resolved through the database-local
//! placeholder lattice. All file access goes through vfile so browser-hosted
//! sessions use the same code path as native sessions.

use r_core::eval::force_if_promise;
use r_core::heap::{LazyDatabaseBacking, LazyDatabaseState, LazyReferenceKey};
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::{env, gnuser, vfile};
use std::io::{Read, Write};

pub(crate) type RecordInventory = std::collections::HashMap<String, (u32, u32)>;

const LAZY_DATABASE_SERIALIZE_VERSION: u32 = 3;
const LAZY_REFERENCE_PREFIX: &str = "env::";

/// One complete in-memory lazy-load database image. Returning bytes rather
/// than writing host files keeps the serializer portable exactly as the
/// reader's vfile discipline requires: native, browser and wasm callers all
/// decide how the two artifacts are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LazyDatabaseArchive {
    /// gzip-wrapped GNU serialization stream for the offset/reference index.
    pub rdx: Vec<u8>,
    /// Concatenated, independently compressed serialization records.
    pub rdb: Vec<u8>,
    /// GNU's compression integer: zero stored, one zlib, two bzip2, three raw LZMA2.
    pub compressed: i32,
    /// Variable offset inventory in caller-supplied order.
    pub variables: Vec<(String, (u32, u32))>,
    /// Persistent environment inventory in stable `env::N` key order.
    pub references: Vec<(String, LazyReferenceKey)>,
}

#[derive(Default)]
struct PersistentDiscovery {
    keys: std::collections::HashMap<ValueId, String>,
    ordered: Vec<ValueId>,
    scanned_objects: std::collections::HashSet<ValueId>,
    queued_environment_records: std::collections::HashSet<ValueId>,
    finished_environment_records: std::collections::HashSet<ValueId>,
}

enum DiscoveryTask {
    Value(ValueId),
    EnvironmentRecord(ValueId),
}

fn environment_is_wire_special(heap: &r_core::heap::Heap, value: ValueId) -> bool {
    if matches!(
        value,
        ValueId::EMPTY_ENV | ValueId::BASE_ENV | ValueId::GLOBAL_ENV
    ) {
        return true;
    }
    if heap.packages.global_env_id == Some(value)
        || heap.packages.base_env_id == Some(value)
        || heap.packages.base_namespace_id == Some(value)
    {
        return true;
    }
    heap.packages
        .package_registry
        .values()
        .any(|env| *env == value)
}

fn push_discovery_values(
    tasks: &mut Vec<DiscoveryTask>,
    values: impl IntoIterator<Item = ValueId>,
) {
    let mut values: Vec<ValueId> = values.into_iter().collect();
    for value in values.drain(..).rev() {
        tasks.push(DiscoveryTask::Value(value));
    }
}

fn queue_persistent_environment(
    discovery: &mut PersistentDiscovery,
    value: ValueId,
    tasks: &mut Vec<DiscoveryTask>,
) {
    if !discovery.keys.contains_key(&value) {
        let key = format!("{LAZY_REFERENCE_PREFIX}{}", discovery.ordered.len() + 1);
        discovery.keys.insert(value, key);
        discovery.ordered.push(value);
    }
    if discovery.queued_environment_records.insert(value) {
        tasks.push(DiscoveryTask::EnvironmentRecord(value));
    }
}

/// Queue the same object edges the GNU serializer will encounter, in wire
/// order. Non-environment objects are deliberately not identity-shortcut by
/// the format except for external/weak references, but scanning each object
/// once is sufficient here: persistent discovery only needs the first path
/// through which every environment can be encountered.
fn queue_value_edges(heap: &r_core::heap::Heap, value: ValueId, tasks: &mut Vec<DiscoveryTask>) {
    let Some(slot) = heap.get(value) else {
        return;
    };
    let attrib = slot.attrib;
    let mut ordered = Vec::new();
    match &slot.body {
        RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
            ordered.extend([attrib, *tag, *car, *cdr]);
        }
        RObject::Closure { formals, body, env } => {
            let body = heap.compiled_body(value).unwrap_or(*body);
            ordered.extend([attrib, *env, *formals, body]);
        }
        RObject::Promise {
            expr,
            env,
            value: promised,
        } => {
            ordered.push(attrib);
            if *env != ValueId::NIL {
                ordered.push(*env);
            }
            ordered.extend([*promised, *expr]);
        }
        RObject::List(items) | RObject::Expression(items) => {
            ordered.extend(items.iter().copied());
            ordered.push(attrib);
        }
        RObject::Bytecode(chunk) => {
            ordered.extend(chunk.constants.iter().copied());
            ordered.push(attrib);
        }
        RObject::External(payload) => {
            if let Some(pointer) = payload.downcast_ref::<r_core::object::ExternalPointer>() {
                ordered.extend([pointer.protected, pointer.tag]);
            }
            ordered.push(attrib);
        }
        RObject::Symbol { .. } | RObject::Primitive(_) => {}
        _ => ordered.push(attrib),
    }
    push_discovery_values(tasks, ordered);
}

fn environment_binding_entries(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    environment: ValueId,
) -> Vec<(String, ValueId)> {
    let mut entries: Vec<(String, ValueId)> = env::frame_symbols(heap, environment)
        .into_iter()
        .filter_map(|sym| {
            let binding = env::lookup_in_frame(heap, environment, sym)?;
            (binding.value != ValueId::UNBOUND)
                .then(|| (interner.symbol_name(sym).to_string(), binding.value))
        })
        .collect();
    // GNU envlist starts with ls(e, all.names=TRUE), whose result is sorted.
    // Sorting here is therefore semantic rather than cosmetic: nested
    // persistent keys are discovered in the same order on every host.
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn attribute_entries(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<(String, ValueId)> {
    let mut entries = Vec::new();
    let mut cursor = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
            entries.push((interner.symbol_name(*name).to_string(), *car));
        }
        cursor = *cdr;
    }
    entries
}

fn environment_inherits_class(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    environment: ValueId,
    class: &str,
) -> bool {
    attribute_entries(heap, interner, environment)
        .into_iter()
        .find(|(name, _)| name == "class")
        .and_then(|(_, value)| match heap.object(value) {
            Some(RObject::String(items)) => Some(
                items
                    .iter()
                    .any(|item| interner.string_text(*item) == class),
            ),
            _ => None,
        })
        .unwrap_or(false)
}

fn split_lazy_binding_names(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    environment: ValueId,
    entries: &[(String, ValueId)],
) -> Vec<String> {
    if !environment_inherits_class(heap, interner, environment, "srcfile") {
        return Vec::new();
    }
    entries
        .iter()
        .filter(|&(name, _)| matches!(name.as_str(), "lines" | "parseData"))
        .map(|(name, _)| name.clone())
        .collect()
}

fn scan_environment_record(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    discovery: &mut PersistentDiscovery,
    environment: ValueId,
    tasks: &mut Vec<DiscoveryTask>,
) {
    if !discovery.finished_environment_records.insert(environment) {
        return;
    }
    let entries = environment_binding_entries(heap, interner, environment);
    let lazy_names = split_lazy_binding_names(heap, interner, environment, &entries);
    let mut ordered = Vec::new();
    for (name, value) in &entries {
        if !lazy_names.iter().any(|lazy| lazy == name) {
            ordered.push(*value);
        }
    }
    if let Some(RObject::Environment { enclos, .. }) = heap.object(environment) {
        ordered.push(*enclos);
    }
    ordered.extend(
        attribute_entries(heap, interner, environment)
            .into_iter()
            .map(|(_, value)| value),
    );
    // GNU writes the eager environment record first, then each srcfile
    // lines/parseData payload as an independent lazy record. Keeping those
    // values after the eager traversal mirrors the key-assignment order.
    for lazy_name in lazy_names {
        if let Some((_, value)) = entries.iter().find(|(name, _)| name == &lazy_name) {
            ordered.push(*value);
        }
    }
    push_discovery_values(tasks, ordered);
}

/// Discover every non-special environment the database serialization can
/// encounter. GNU discovers these lazily through its persistent hook; the
/// two-pass arrangement is the same graph closure with deterministic key
/// assignment and, crucially in Rust, no reentrant mutable serializer state.
fn discover_persistent_environments(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    variables: &[(String, ValueId)],
) -> PersistentDiscovery {
    let mut discovery = PersistentDiscovery::default();
    let mut tasks = Vec::new();
    push_discovery_values(
        &mut tasks,
        variables
            .iter()
            .map(|(_, value)| *value)
            .collect::<Vec<_>>(),
    );
    while let Some(task) = tasks.pop() {
        match task {
            DiscoveryTask::Value(value) => {
                if value.is_sentinel() {
                    continue;
                }
                if matches!(heap.object(value), Some(RObject::Environment { .. })) {
                    if !environment_is_wire_special(heap, value) {
                        queue_persistent_environment(&mut discovery, value, &mut tasks);
                    }
                    continue;
                }
                if !discovery.scanned_objects.insert(value) {
                    continue;
                }
                queue_value_edges(heap, value, &mut tasks);
            }
            DiscoveryTask::EnvironmentRecord(environment) => {
                scan_environment_record(heap, interner, &mut discovery, environment, &mut tasks);
            }
        }
    }
    discovery
}

fn make_string_vector(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    values: &[String],
) -> ValueId {
    let items = values
        .iter()
        .map(|value| interner.intern_string(value))
        .collect();
    heap.alloc(RObject::String(items))
}

fn make_named_list(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    entries: Vec<(String, ValueId)>,
) -> Result<ValueId, String> {
    let names: Vec<String> = entries.iter().map(|(name, _)| name.clone()).collect();
    let values: Vec<ValueId> = entries.into_iter().map(|(_, value)| value).collect();
    let list = heap.alloc(RObject::List(values));
    let names = make_string_vector(heap, interner, &names);
    r_core::prim::copy_with_attrib(heap, interner, list, "names", names)
        .map_err(|error| format!("cannot shape lazy-load named list: {error:?}"))
}

fn attributes_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    environment: ValueId,
) -> Result<ValueId, String> {
    let entries = attribute_entries(heap, interner, environment);
    if entries.is_empty() {
        Ok(ValueId::NIL)
    } else {
        make_named_list(heap, interner, entries)
    }
}

fn environment_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    environment: ValueId,
) -> Result<(ValueId, Vec<(String, ValueId)>), String> {
    let entries = environment_binding_entries(heap, interner, environment);
    let lazy_names = split_lazy_binding_names(heap, interner, environment, &entries);
    let mut eager_entries = Vec::new();
    let mut lazy_entries = Vec::new();
    for (name, value) in entries {
        if lazy_names.iter().any(|lazy| lazy == &name) {
            lazy_entries.push((name, value));
        } else {
            eager_entries.push((name, value));
        }
    }
    let bindings = make_named_list(heap, interner, eager_entries)?;
    let enclos = match heap.object(environment) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => return Err("persistent reference target is not an environment".to_string()),
    };
    let attributes = attributes_record(heap, interner, environment)?;
    let is_s4 = heap.get(environment).is_some_and(|slot| slot.flags.s4);
    let is_s4 = heap.alloc(RObject::Logical(vec![is_s4 as i32]));
    let locked = heap.alloc(RObject::Logical(vec![
        env::is_locked(heap, environment) as i32
    ]));
    let record = make_named_list(
        heap,
        interner,
        vec![
            ("bindings".to_string(), bindings),
            ("enclos".to_string(), enclos),
            ("attributes".to_string(), attributes),
            ("isS4".to_string(), is_s4),
            ("locked".to_string(), locked),
        ],
    )?;
    Ok((record, lazy_entries))
}

fn primitive_print_name(id: r_core::primitive_ids::PrimitiveId) -> Option<String> {
    crate::primitives::primitive_names()
        .iter()
        .find(|name| crate::primitives::primitive_id_for_name(name) == Some(id))
        .map(|name| (*name).to_string())
}

fn serialize_database_value(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    value: ValueId,
    persistent_keys: &std::collections::HashMap<ValueId, String>,
) -> Vec<u8> {
    let namer = |value: ValueId| -> Option<Vec<String>> {
        persistent_keys.get(&value).map(|key| vec![key.clone()])
    };
    gnuser::encode_rds_with_persistent_namer(
        heap,
        interner,
        value,
        gnuser::WireFormat::Xdr,
        LAZY_DATABASE_SERIALIZE_VERSION,
        &primitive_print_name,
        Some(&namer),
    )
}

fn zlib_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder
        .write_all(payload)
        .map_err(|error| format!("zlib lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("zlib lazy-load compression finish failed: {error}"))
}

fn bzip2_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
    encoder
        .write_all(payload)
        .map_err(|error| format!("bzip2 lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("bzip2 lazy-load compression finish failed: {error}"))
}

fn lzma2_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder =
        lzma_rust2::Lzma2Writer::new(Vec::new(), lzma_rust2::Lzma2Options::with_preset(6));
    encoder
        .write_all(payload)
        .map_err(|error| format!("xz lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("xz lazy-load compression finish failed: {error}"))
}

/// Apply exactly the compression envelope GNU's R_compress1/2/3 write: a
/// system-independent big-endian uncompressed length, then generation one
/// zlib bytes directly or the generation two/three codec marker. The bzip2
/// and xz generations retain GNU's plaintext fallback for expansions.
fn compress_database_record(payload: &[u8], compressed: i32) -> Result<Vec<u8>, String> {
    let length = u32::try_from(payload.len())
        .map_err(|_| "lazy-load record exceeds GNU's 32-bit compression envelope".to_string())?;
    if compressed == 0 {
        return Ok(payload.to_vec());
    }
    let mut out = length.to_be_bytes().to_vec();
    match compressed {
        1 => out.extend_from_slice(&zlib_compress(payload)?),
        2 => {
            let compressed_bytes = bzip2_compress(payload)?;
            if compressed_bytes.len() > payload.len() {
                out.push(b'0');
                out.extend_from_slice(payload);
            } else {
                out.push(b'2');
                out.extend_from_slice(&compressed_bytes);
            }
        }
        3 => {
            let compressed_bytes = lzma2_compress(payload)?;
            if compressed_bytes.len() > payload.len() + 5 {
                out.push(b'0');
                out.extend_from_slice(payload);
            } else {
                out.push(b'Z');
                out.extend_from_slice(&compressed_bytes);
            }
        }
        _ => {
            return Err(format!(
                "unsupported lazy-load compression integer {compressed}"
            ));
        }
    }
    Ok(out)
}

fn append_database_record(
    rdb: &mut Vec<u8>,
    payload: &[u8],
    compressed: i32,
) -> Result<(u32, u32), String> {
    let record = compress_database_record(payload, compressed)?;
    let offset = u32::try_from(rdb.len())
        .map_err(|_| "lazy-load database exceeds GNU's 32-bit offset inventory".to_string())?;
    let length = u32::try_from(record.len()).map_err(|_| {
        "lazy-load record exceeds GNU's signed integer offset inventory".to_string()
    })?;
    if offset > i32::MAX as u32 || length > i32::MAX as u32 {
        return Err("lazy-load database exceeds GNU's signed integer offset inventory".to_string());
    }
    rdb.extend_from_slice(&record);
    Ok((offset, length))
}

fn integer_pair_value(heap: &mut r_core::heap::Heap, pair: (u32, u32)) -> ValueId {
    heap.alloc(RObject::Integer(vec![pair.0 as i32, pair.1 as i32]))
}

fn reference_index_value(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    reference: &LazyReferenceKey,
) -> Result<ValueId, String> {
    match reference {
        LazyReferenceKey::Eager(offset, size) => Ok(integer_pair_value(heap, (*offset, *size))),
        LazyReferenceKey::Split { eager, lazy } => {
            let eager = integer_pair_value(heap, *eager);
            let mut lazy_entries: Vec<(String, ValueId)> = lazy
                .iter()
                .map(|(name, pair)| (name.clone(), integer_pair_value(heap, *pair)))
                .collect();
            lazy_entries.sort_by(|a, b| a.0.cmp(&b.0));
            let lazy_keys = make_named_list(heap, interner, lazy_entries)?;
            make_named_list(
                heap,
                interner,
                vec![
                    ("eagerKey".to_string(), eager),
                    ("lazyKeys".to_string(), lazy_keys),
                ],
            )
        }
    }
}

fn database_index_value(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    variables: &[(String, (u32, u32))],
    references: &[(String, LazyReferenceKey)],
    compressed: i32,
) -> Result<ValueId, String> {
    let variable_entries = variables
        .iter()
        .map(|(name, pair)| (name.clone(), integer_pair_value(heap, *pair)))
        .collect();
    let variables = make_named_list(heap, interner, variable_entries)?;

    let mut ordered_references: Vec<(String, LazyReferenceKey)> = references.to_vec();
    // ls(envenv, all.names=TRUE) is lexical in GNU, so env::10 precedes
    // env::2 in the index even though the key assignment was numeric.
    ordered_references.sort_by(|a, b| a.0.cmp(&b.0));
    let mut reference_entries = Vec::new();
    for (name, reference) in ordered_references {
        let value = reference_index_value(heap, interner, &reference)?;
        reference_entries.push((name, value));
    }
    let references = make_named_list(heap, interner, reference_entries)?;
    let compressed = if matches!(compressed, 0 | 1) {
        heap.alloc(RObject::Logical(vec![compressed]))
    } else {
        heap.alloc(RObject::Integer(vec![compressed]))
    };
    make_named_list(
        heap,
        interner,
        vec![
            ("variables".to_string(), variables),
            ("references".to_string(), references),
            ("compressed".to_string(), compressed),
        ],
    )
}

fn gzip_index(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder
        .write_all(payload)
        .map_err(|error| format!("gzip lazy-load index compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("gzip lazy-load index finish failed: {error}"))
}

/// Serialize a named object inventory into GNU's lazy-load database format.
///
/// The writer performs GNU's persistent-reference closure before emitting
/// bytes: every non-special environment reachable from the variables — including
/// enclosure chains, attributes, promise environments, bytecode constants and
/// compiled-closure side-table bodies — receives a stable `env::N` key. Cyclic
/// and shared environments therefore cross independent records as PERSISTSXP
/// names instead of being duplicated. Source-file environments split `lines`
/// and `parseData` into eagerKey/lazyKeys records exactly as
/// tools:::makeLazyLoadDB arranges.
pub fn write_database(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    variables: &[(String, ValueId)],
    compressed: i32,
) -> Result<LazyDatabaseArchive, String> {
    if !(0..=3).contains(&compressed) {
        return Err(format!(
            "unsupported lazy-load compression integer {compressed}"
        ));
    }
    let mut seen_names = std::collections::HashSet::new();
    for (name, _) in variables {
        if name.is_empty() {
            return Err("lazy-load variable names must be non-empty".to_string());
        }
        if !seen_names.insert(name.clone()) {
            return Err(format!("duplicate lazy-load variable name '{name}'"));
        }
    }

    let discovery = discover_persistent_environments(heap, interner, variables);
    let persistent_keys = discovery.keys.clone();
    let mut rdb = Vec::new();
    let mut references = Vec::new();

    for environment in discovery.ordered.iter().copied() {
        let key = persistent_keys
            .get(&environment)
            .cloned()
            .ok_or_else(|| "persistent environment discovery lost its assigned key".to_string())?;
        let (record, lazy_entries) = environment_record(heap, interner, environment)?;
        let plain = serialize_database_value(heap, interner, record, &persistent_keys);
        let eager = append_database_record(&mut rdb, &plain, compressed)?;
        let reference = if lazy_entries.is_empty() {
            LazyReferenceKey::Eager(eager.0, eager.1)
        } else {
            let mut lazy = RecordInventory::new();
            for (name, value) in lazy_entries {
                let plain = serialize_database_value(heap, interner, value, &persistent_keys);
                lazy.insert(name, append_database_record(&mut rdb, &plain, compressed)?);
            }
            LazyReferenceKey::Split { eager, lazy }
        };
        references.push((key, reference));
    }

    let mut variable_keys = Vec::with_capacity(variables.len());
    for (name, value) in variables {
        let plain = serialize_database_value(heap, interner, *value, &persistent_keys);
        let pair = append_database_record(&mut rdb, &plain, compressed)?;
        variable_keys.push((name.clone(), pair));
    }

    let index = database_index_value(heap, interner, &variable_keys, &references, compressed)?;
    let index_plain = gnuser::encode_rds(
        heap,
        interner,
        index,
        gnuser::WireFormat::Xdr,
        LAZY_DATABASE_SERIALIZE_VERSION,
        &primitive_print_name,
    );
    let rdx = gzip_index(&index_plain)?;
    Ok(LazyDatabaseArchive {
        rdx,
        rdb,
        compressed,
        variables: variable_keys,
        references,
    })
}

/// Store a complete archive through the session vfile lattice. The data file
/// is written before the index so a failed write never leaves a visible `.rdx`
/// inventory pointing at an absent `.rdb`.
pub fn store_database(
    heap: &mut r_core::heap::Heap,
    filebase: &str,
    archive: &LazyDatabaseArchive,
) -> std::io::Result<()> {
    vfile::write_file(heap, &format!("{filebase}.rdb"), &archive.rdb)?;
    vfile::write_file(heap, &format!("{filebase}.rdx"), &archive.rdx)
}

fn vector_elements(heap: &r_core::heap::Heap, value: ValueId) -> Vec<ValueId> {
    match heap.object(value) {
        Some(RObject::List(items)) | Some(RObject::Expression(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn string_elements(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<String> {
    match heap.object(value) {
        Some(RObject::String(items)) => items
            .iter()
            .map(|item| interner.string_text(*item).to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn named_list_parts(
    heap: &r_core::heap::Heap,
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

fn integer_pair(heap: &r_core::heap::Heap, value: ValueId) -> Option<(u32, u32)> {
    match heap.object(value) {
        Some(RObject::Integer(items)) if items.len() == 2 => {
            let offset = u32::try_from(items[0]).ok()?;
            let size = u32::try_from(items[1]).ok()?;
            Some((offset, size))
        }
        _ => None,
    }
}

fn decode_offset_inventory(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<RecordInventory> {
    let mut out = RecordInventory::new();
    for (name, element) in named_list_parts(heap, interner, value) {
        out.insert(name, integer_pair(heap, element)?);
    }
    Some(out)
}

fn decode_reference_inventory(
    heap: &r_core::heap::Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<std::collections::HashMap<String, LazyReferenceKey>> {
    let mut out = std::collections::HashMap::new();
    for (name, element) in named_list_parts(heap, interner, value) {
        if let Some(pair) = integer_pair(heap, element) {
            out.insert(name, LazyReferenceKey::Eager(pair.0, pair.1));
            continue;
        }
        let fields = named_list_parts(heap, interner, element);
        let eager = fields
            .iter()
            .find(|(name, _)| name == "eagerKey")
            .and_then(|(_, value)| integer_pair(heap, *value))?;
        let lazy_value = fields
            .iter()
            .find(|(name, _)| name == "lazyKeys")
            .map(|(_, value)| *value)?;
        let mut lazy = RecordInventory::new();
        for (lazy_name, lazy_value) in named_list_parts(heap, interner, lazy_value) {
            lazy.insert(lazy_name, integer_pair(heap, lazy_value)?);
        }
        out.insert(name, LazyReferenceKey::Split { eager, lazy });
    }
    Some(out)
}

/// Decode one gzip-wrapped `.rdx` inventory through the GNU serialization
/// reader — deliberately not the baked RBG1 conversion codec.
fn decode_database_index(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Option<(
    RecordInventory,
    std::collections::HashMap<String, LazyReferenceKey>,
    i32,
)> {
    let (root, _) = gnuser::decode_rds_stream(
        heap,
        interner,
        || flate2::bufread::GzDecoder::new(bytes),
        None,
        default_env,
        &crate::primitives::primitive_id_for_name,
        None,
    )
    .ok()??;
    let fields = vector_elements(heap, root);
    if fields.len() != 3 {
        return None;
    }
    let variables = decode_offset_inventory(heap, interner, fields[0])?;
    let references = decode_reference_inventory(heap, interner, fields[1])?;
    let compressed = match heap.object(fields[2]) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0),
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0),
        _ => return None,
    };
    Some((variables, references, compressed))
}

/// GNU mode 1 implies zlib, modes 2 and 3 have an explicit codec tag.
/// Stored records are borrowed directly, including mode 0 without a header.
enum Record<'a> {
    Stored(&'a [u8]),
    Compressed(Compressed<'a>),
}

struct Compressed<'a> {
    codec: Codec,
    bytes: &'a [u8],
    expected: u32,
}

enum Codec {
    Zlib,
    Bzip2,
    Lzma2,
}

impl Compressed<'_> {
    fn window_bytes(&self) -> usize {
        match self.codec {
            Codec::Zlib | Codec::Bzip2 => 0,
            Codec::Lzma2 => self
                .expected
                .clamp(4096, lzma_rust2::LzmaOptions::DICT_SIZE_DEFAULT)
                .next_power_of_two() as usize,
        }
    }

    fn open(&self) -> Box<dyn Read + '_> {
        match self.codec {
            Codec::Zlib => Box::new(flate2::bufread::ZlibDecoder::new(self.bytes)),
            Codec::Bzip2 => Box::new(bzip2::bufread::BzDecoder::new(self.bytes)),
            Codec::Lzma2 => {
                let window = self.window_bytes() as u32;
                Box::new(lzma_rust2::Lzma2Reader::new(self.bytes, window, None))
            }
        }
    }
}

fn record_envelope(record: &[u8], compressed: i32) -> Option<Record<'_>> {
    if compressed == 0 {
        return Some(Record::Stored(record));
    }
    let (header, body) = record.split_first_chunk::<4>()?;
    let expected = u32::from_be_bytes(*header);
    let (tag, bytes) = match compressed {
        1 => (b'1', body),
        2 | 3 => {
            let (&tag, bytes) = body.split_first()?;
            (tag, bytes)
        }
        _ => return None,
    };
    let codec = match tag {
        b'0' => return (bytes.len() == expected as usize).then_some(Record::Stored(bytes)),
        b'1' => Codec::Zlib,
        b'2' => Codec::Bzip2,
        b'Z' if compressed == 3 => Codec::Lzma2,
        _ => return None,
    };
    Some(Record::Compressed(Compressed {
        codec,
        bytes,
        expected,
    }))
}

impl Record<'_> {
    fn decode(
        &self,
        heap: &mut r_core::heap::Heap,
        interner: &mut SymbolInterner,
        default_env: ValueId,
        resolver: Option<gnuser::PersistentRestore<'_>>,
    ) -> std::io::Result<Option<(ValueId, usize)>> {
        let lookup = &crate::primitives::primitive_id_for_name;
        match self {
            Self::Stored(bytes) => Ok(gnuser::decode_rds_with_restore(
                heap,
                interner,
                bytes,
                default_env,
                lookup,
                resolver,
            )),
            Self::Compressed(record) => gnuser::decode_rds_stream_with_restore(
                heap,
                interner,
                || record.open(),
                Some(record.expected as usize),
                default_env,
                lookup,
                resolver,
            ),
        }
    }
}

/// Only baked RBG1 datasets use a slice-only decoder. GNU databases use
/// Record::decode and never materialize an intermediate plaintext frame.
pub(crate) fn decompress_record(record: &[u8], compressed: i32) -> Option<Vec<u8>> {
    match record_envelope(record, compressed)? {
        Record::Stored(bytes) => Some(bytes.to_vec()),
        Record::Compressed(record) => {
            let mut out = Vec::new();
            record
                .open()
                .take(u64::from(record.expected) + 1)
                .read_to_end(&mut out)
                .ok()?;
            (out.len() == record.expected as usize).then_some(out)
        }
    }
}

type LazyDatabaseParts = (usize, LazyDatabaseBacking, i32, (u32, u32), ValueId);

fn database_parts(
    heap: &r_core::heap::Heap,
    package: &str,
    name: &str,
) -> Option<LazyDatabaseParts> {
    let runtime = heap.packages.namespace_runtime.get(package)?;
    let namespace = runtime.namespace_env.unwrap_or(ValueId::EMPTY_ENV);
    for (index, database) in runtime.lazy_databases.iter().enumerate() {
        if let Some(pair) = database
            .variables
            .get(name)
            .or_else(|| database.lazy_entries.get(name))
            .copied()
        {
            return Some((
                index,
                database.backing.clone()?,
                database.compressed,
                pair,
                namespace,
            ));
        }
    }
    None
}

fn bytecode_error(
    path: &str,
    offset: usize,
    length: usize,
    issue: gnuser::BytecodeIssue,
) -> String {
    format!(
        "lazy-load database '{path}' record at offset {offset} length {length} contains {issue}"
    )
}

/// Read only the requested extent. Retain the encoded bytes across
/// both codec passes and any reentrant hook, even if the hook rewrites
/// the source file. No plaintext staging buffer is necessary.
pub(crate) fn fetch_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    path: &str,
    (offset, length): (u32, u32),
    mode: i32,
    hook: ValueId,
    caller_env: ValueId,
) -> r_core::eval::EvalResult {
    use r_core::eval::{EvalError, RSignal, eval};
    let bad_extent = || EvalError::TypeError("bad offset/length argument");
    let offset = offset as usize;
    let length = length as usize;
    let end = offset.checked_add(length).ok_or_else(bad_extent)?;
    let available = vfile::file_len(heap, path).map_err(|error| {
        let reason = match error.kind() {
            std::io::ErrorKind::NotFound => "No such file or directory",
            std::io::ErrorKind::PermissionDenied => "Permission denied",
            _ => "cannot read file",
        };
        EvalError::Condition(format!("cannot open file '{path}': {reason}"))
    })?;
    if end > available {
        return Err(bad_extent().into());
    }
    let encoded = heap.reserve_diagnostic(length)?;
    let raw = vfile::read_file_at(heap, path, offset, length).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            bad_extent()
        } else {
            EvalError::Condition(format!("read failed on {path}"))
        }
    })?;
    let corrupt = || EvalError::Condition(format!("lazy-load database '{path}' is corrupt"));
    let Some(record) = record_envelope(&raw, mode) else {
        if let Some(&tag) = raw.get(4)
            && matches!(mode, 2 | 3)
            && !matches!(tag, b'0' | b'1' | b'2')
            && !(mode == 3 && tag == b'Z')
        {
            crate::primitives::signal_warning(
                heap,
                interner,
                &format!("unknown type in R_decompress{mode}"),
                caller_env,
            )?;
        }
        return Err(corrupt().into());
    };
    let global = heap.packages.global_env_id.unwrap_or(caller_env);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(hook);
    let failure = std::cell::Cell::<Option<RSignal>>::new(None);
    let restore = |heap: &mut r_core::heap::Heap, interner: &mut SymbolInterner, keys: ValueId| {
        if hook == ValueId::NIL {
            failure.set(Some(
                EvalError::TypeError("no restore method available").into(),
            ));
            return None;
        }
        if heap
            .limits
            .node_cap
            .is_some_and(|cap| cap.saturating_sub(heap.live_count()) < 2)
        {
            failure.set(Some(
                EvalError::TypeError("arena node limit exceeded").into(),
            ));
            return None;
        }
        // GNU CallHook evaluates the hook object with a single, complete
        // character vector in the global environment. Preserve R signals.
        let args = heap.alloc(RObject::Pairlist {
            car: keys,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: hook,
            cdr: args,
            tag: ValueId::NIL,
        });
        match eval(heap, interner, call, global) {
            Ok(value) => Some(roots.protect(value)),
            Err(signal) => {
                failure.set(Some(signal));
                None
            }
        }
    };
    let namespace = |heap: &mut r_core::heap::Heap, interner: &mut SymbolInterner, name: &str| {
        // Only reactivate already decoded, bundled namespaces. Serialized names
        // must never cause a search of .libPaths() or evaluation of package files.
        crate::packages::asset_for_package(name)?;
        heap.packages.namespace_runtime.get(name)?.namespace_env?;
        match crate::primitives::load_namespace_impl(heap, interner, name) {
            Ok(value) => Some(roots.protect(value)),
            Err(signal) => {
                failure.set(Some(signal));
                None
            }
        }
    };
    let codec_window = match &record {
        Record::Stored(_) => None,
        Record::Compressed(compressed_record) => {
            let stream_buf = (compressed_record.expected as usize).clamp(1, 8192);
            heap.check_allocation(stream_buf, 1)?;
            let window = compressed_record.window_bytes();
            if window > 0 {
                Some(heap.reserve_workspace(window)?)
            } else {
                None
            }
        }
    };
    let issue = std::cell::Cell::new(None);
    let decoded = record
        .decode(
            heap,
            interner,
            global,
            Some(gnuser::PersistentRestore::LazyFetch {
                restore: &restore,
                namespace: &namespace,
                issue: &issue,
            }),
        )
        .map_err(|_| corrupt())?;
    drop(codec_window);
    if let Some(error) = failure.take() {
        return Err(error);
    }
    heap.check_numerical_limits()?;
    let Some((value, _)) = decoded else {
        if let Some(problem) = issue.get() {
            return Err(EvalError::Condition(bytecode_error(path, offset, length, problem)).into());
        }
        if mode == 0 && !matches!(raw.first(), Some(b'X' | b'B' | b'A' | b'\n')) {
            return Err(EvalError::TypeError("unknown input format").into());
        }
        return Err(corrupt().into());
    };
    roots.protect(value);
    drop(raw);
    drop(encoded);
    let value = force_if_promise(heap, interner, value)?;
    heap.eval.visible = true;
    Ok(value)
}

fn eval_error_message(error: r_core::eval::EvalError) -> String {
    match error {
        r_core::eval::EvalError::TypeError(msg) => msg.to_string(),
        r_core::eval::EvalError::Condition(msg) => msg,
        other => format!("{other:?}"),
    }
}

fn decode_database_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    backing: &LazyDatabaseBacking,
    compressed: i32,
    pair: (u32, u32),
    default_env: ValueId,
    placeholders: &std::collections::HashMap<String, ValueId>,
) -> Result<(ValueId, Vec<String>), String> {
    let LazyDatabaseBacking::SessionFile(path) = backing;
    let offset =
        usize::try_from(pair.0).map_err(|_| "lazy database offset overflow".to_string())?;
    let length =
        usize::try_from(pair.1).map_err(|_| "lazy database length overflow".to_string())?;
    let end = offset
        .checked_add(length)
        .ok_or_else(|| "lazy database extent overflow".to_string())?;
    let available = vfile::file_len(heap, path).map_err(|error| {
        format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: {error}",
            pair.0, pair.1
        )
    })?;
    if end > available {
        return Err(format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: unexpected end of file",
            pair.0, pair.1
        ));
    }
    let encoded = heap.reserve_workspace(length).map_err(eval_error_message)?;
    let raw = vfile::read_file_at(heap, path, offset, length).map_err(|error| {
        format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: {error}",
            pair.0, pair.1
        )
    })?;
    let invalid_envelope = || {
        format!(
            "lazy-load database '{path}' record at offset {} length {} has invalid compression envelope",
            pair.0, pair.1
        )
    };
    let record = record_envelope(&raw, compressed).ok_or_else(invalid_envelope)?;
    let codec_window = match &record {
        Record::Stored(_) => None,
        Record::Compressed(compressed_record) => {
            let stream_buf = (compressed_record.expected as usize).clamp(1, 8192);
            heap.check_allocation(stream_buf, 1)
                .map_err(eval_error_message)?;
            let window = compressed_record.window_bytes();
            if window > 0 {
                Some(heap.reserve_workspace(window).map_err(eval_error_message)?)
            } else {
                None
            }
        }
    };
    let encountered = std::cell::RefCell::new(Vec::new());
    let resolver = |names: &[String]| {
        let [key] = names else {
            return None;
        };
        encountered.borrow_mut().push(key.clone());
        placeholders.get(key).copied()
    };
    let issue = std::cell::Cell::new(None);
    let decoded = record
        .decode(
            heap,
            interner,
            default_env,
            Some(gnuser::PersistentRestore::Package {
                resolve: &resolver,
                issue: &issue,
            }),
        )
        .map_err(|_| invalid_envelope())?;
    drop(codec_window);
    drop(raw);
    drop(encoded);
    heap.check_numerical_limits().map_err(eval_error_message)?;
    let Some((value, _)) = decoded else {
        if let Some(problem) = issue.get() {
            return Err(bytecode_error(path, offset, length, problem));
        }
        if heap.limits.memory_cap_tripped {
            return Err("memory limit exceeded".to_string());
        }
        return Err(format!(
            "lazy-load database '{path}' record at offset {} length {} is not a valid GNU serialization stream",
            pair.0, pair.1
        ));
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    // GNU forces a promise if the serialized record itself is one. Package
    // records ordinarily are direct values, but keeping the rule here makes
    // the fetch primitive faithful rather than shape-dependent.
    let value = if matches!(heap.object(value), Some(RObject::Promise { .. })) {
        force_if_promise(heap, interner, value).map_err(|_| {
            format!(
                "lazy-load database '{path}' promise record at offset {} length {} failed to force",
                pair.0, pair.1
            )
        })?
    } else {
        value
    };
    Ok((value, encountered.into_inner()))
}

fn reference_parts(
    heap: &r_core::heap::Heap,
    package: &str,
    database_index: usize,
    key: &str,
) -> Option<(LazyDatabaseBacking, i32, LazyReferenceKey, ValueId, ValueId)> {
    let runtime = heap.packages.namespace_runtime.get(package)?;
    let database = runtime.lazy_databases.get(database_index)?;
    Some((
        database.backing.clone()?,
        database.compressed,
        database.references.get(key)?.clone(),
        *database.reference_envs.get(key)?,
        runtime.namespace_env.unwrap_or(ValueId::EMPTY_ENV),
    ))
}

fn lazy_entry_token(database_index: usize, environment_key: &str, name: &str) -> String {
    format!("\u{1f}gnu-lazyref\u{1f}{database_index}\u{1f}{environment_key}\u{1f}{name}")
}

/// Materialize one persistent environment and every reference encountered
/// while decoding it. The placeholder exists before any fetch, exactly as
/// lazyload.R's envhook cache arranges, so cyclic environment graphs close
/// over one identity rather than recursing forever. Decode and validate every
/// reachable reference before installing bindings or marking any key loaded so
/// a budget or I/O failure leaves every placeholder cleanly retryable.
fn ensure_database_reference_materialized(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    database_index: usize,
    key: &str,
) -> Result<ValueId, String> {
    let placeholders = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.reference_envs.clone())
        .unwrap_or_default();
    let roots = heap.eval.eval_roots.frame();
    let mut decoded = Vec::new();
    let mut queue = vec![key.to_string()];
    let mut queued = std::collections::HashSet::new();
    queued.insert(key.to_string());
    while let Some(current) = queue.pop() {
        let already = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.lazy_databases.get(database_index))
            .is_some_and(|database| database.materialized_references.contains(&current));
        if already {
            continue;
        }
        let (backing, compressed, reference, environment, namespace) =
            reference_parts(heap, package, database_index, &current).ok_or_else(|| {
                format!("lazy-load reference '{current}' is missing from package '{package}'")
            })?;
        let eager = match &reference {
            LazyReferenceKey::Eager(offset, size) => (*offset, *size),
            LazyReferenceKey::Split { eager, .. } => *eager,
        };
        let (record, encountered) = decode_database_record(
            heap,
            interner,
            &backing,
            compressed,
            eager,
            namespace,
            &placeholders,
        )?;
        roots.protect(record);
        if vector_elements(heap, record).len() != 5
            || !matches!(heap.object(environment), Some(RObject::Environment { .. }))
        {
            return Err(format!(
                "lazy-load reference '{current}' in package '{package}' is not a GNU environment record"
            ));
        }
        decoded.push((current, reference, environment, namespace, record));
        for dependency in encountered {
            if queued.insert(dependency.clone()) {
                queue.push(dependency);
            }
        }
    }
    for (current, reference, environment, namespace, record) in decoded {
        crate::packages::install_reference_record(heap, interner, environment, record)
            .ok_or_else(|| format!("lazy-load reference '{current}' in package '{package}' is not a GNU environment record"))?;
        if let LazyReferenceKey::Split { lazy, .. } = &reference {
            for name in lazy.keys() {
                let token = lazy_entry_token(database_index, &current, name);
                let promise = crate::packages::make_lazy_variable_promise(
                    heap, interner, package, &token, namespace,
                );
                let _ = env::define(heap, environment, interner.intern_symbol(name), promise);
            }
        }
        if let Some(database) = heap
            .packages
            .namespace_runtime
            .get_mut(package)
            .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
        {
            database.materialized_references.insert(current);
        }
    }
    heap.packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .and_then(|database| database.reference_envs.get(key).copied())
        .ok_or_else(|| format!("lazy-load reference '{key}' is missing from package '{package}'"))
}

/// Fetch one ordinary variable or one hidden split-source-record entry from
/// a GNU database attached to the package namespace.
pub(crate) fn load_database_variable_result(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
) -> Result<ValueId, String> {
    let (database_index, backing, compressed, pair, namespace) =
        database_parts(heap, package, name).ok_or_else(|| {
            format!(
                "lazy-load database for package '{package}' is corrupt or missing binding '{name}'"
            )
        })?;
    let placeholders = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.reference_envs.clone())
        .unwrap_or_default();
    let (value, encountered) = decode_database_record(
        heap,
        interner,
        &backing,
        compressed,
        pair,
        namespace,
        &placeholders,
    )?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    for key in encountered {
        let _ =
            ensure_database_reference_materialized(heap, interner, package, database_index, &key)?;
    }
    Ok(value)
}

/// Option-shaped compatibility facade shared with the baked inventory path.
pub(crate) fn load_database_variable(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
) -> Option<ValueId> {
    load_database_variable_result(heap, interner, package, name).ok()
}

/// True when an installed package directory carries GNU's binary lazy-load
/// code database rather than source files.
pub(crate) fn has_code_database(heap: &r_core::heap::Heap, dir: &str, package: &str) -> bool {
    let base = format!("{dir}/R/{package}");
    vfile::file_exists(heap, &format!("{base}.rdx"))
        && vfile::file_exists(heap, &format!("{base}.rdb"))
}

fn attach_database(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    filebase: &str,
) -> Result<usize, String> {
    let index_path = format!("{filebase}.rdx");
    let data_path = format!("{filebase}.rdb");
    let index_len = vfile::file_len(heap, &index_path)
        .map_err(|error| format!("cannot read lazy-load index '{index_path}': {error}"))?;
    let index_charge = heap
        .reserve_workspace(index_len)
        .map_err(eval_error_message)?;
    let index_bytes = vfile::read_file(heap, &index_path)
        .map_err(|error| format!("cannot read lazy-load index '{index_path}': {error}"))?;
    let decoded = decode_database_index(heap, interner, &index_bytes, namespace);
    drop(index_bytes);
    drop(index_charge);
    let (variables, references, compressed) = decoded
        .ok_or_else(|| format!("lazy-load index '{index_path}' is not a GNU database index"))?;

    let database_index = heap
        .packages
        .namespace_runtime
        .get(package)
        .map(|runtime| runtime.lazy_databases.len())
        .unwrap_or(0);
    let mut reference_envs = std::collections::HashMap::new();
    for key in references.keys() {
        reference_envs.insert(key.clone(), env::new_environment(heap, ValueId::EMPTY_ENV));
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry(package.to_string())
        .or_default();
    runtime.namespace_env = Some(namespace);
    let mut lazy_entries = RecordInventory::new();
    for (environment_key, reference) in &references {
        if let LazyReferenceKey::Split { lazy, .. } = reference {
            for (name, pair) in lazy {
                lazy_entries.insert(
                    lazy_entry_token(database_index, environment_key, name),
                    *pair,
                );
            }
        }
    }
    runtime.lazy_databases.push(LazyDatabaseState {
        backing: Some(LazyDatabaseBacking::SessionFile(data_path)),
        compressed,
        variables,
        references,
        lazy_entries,
        reference_envs,
        materialized_references: std::collections::HashSet::new(),
    });
    Ok(database_index)
}

fn database_alias_token(database_index: usize, name: &str) -> String {
    format!("\u{1f}gnu-lazydb\u{1f}{database_index}\u{1f}{name}")
}

fn install_database_promises(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    database_index: usize,
    target: ValueId,
    alias_names: bool,
    skip_namespace_metadata: bool,
) -> Result<(), String> {
    let mut names: Vec<String> = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.variables.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    let namespace = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.namespace_env)
        .unwrap_or(target);
    for name in names {
        if skip_namespace_metadata && name == ".__NAMESPACE__." {
            continue;
        }
        let fetch_name = if alias_names {
            let token = database_alias_token(database_index, &name);
            let pair = heap
                .packages
                .namespace_runtime
                .get(package)
                .and_then(|runtime| runtime.lazy_databases.get(database_index))
                .and_then(|database| database.variables.get(&name))
                .copied()
                .ok_or_else(|| format!("missing lazy database binding '{name}'"))?;
            if let Some(database) = heap
                .packages
                .namespace_runtime
                .get_mut(package)
                .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
            {
                database.lazy_entries.insert(token.clone(), pair);
            }
            token
        } else {
            name.clone()
        };
        let promise = crate::packages::make_lazy_variable_promise(
            heap,
            interner,
            package,
            &fetch_name,
            namespace,
        );
        env::define(heap, target, interner.intern_symbol(&name), promise)
            .map_err(|_| format!("cannot install lazy binding '{name}'"))?;
    }
    Ok(())
}

/// Install the package code database into an already constructed namespace.
/// The namespace must already be registered so NAMESPACESXP self references
/// inside serialized closures resolve to the correct identity. Answers the
/// materialized metadata environment and its exports/lazydata side frames.
pub(crate) fn install_namespace_database(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    dir: &str,
    fallback_exports: ValueId,
) -> Result<(ValueId, ValueId, Option<ValueId>), String> {
    let filebase = format!("{dir}/R/{package}");
    let database_index = attach_database(heap, interner, package, namespace, &filebase)?;

    // GNU keeps the namespace metadata itself in the database. Materialize it
    // before installing the ordinary variable promises exactly as namespace
    // registration does; its persistent references supply exports/imports
    // environment identities.
    let metadata = load_database_variable_result(heap, interner, package, ".__NAMESPACE__.")
        .ok()
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .ok_or_else(|| format!("lazy-load database '{filebase}' has no namespace metadata"))?;
    env::define(
        heap,
        namespace,
        interner.intern_symbol(".__NAMESPACE__."),
        metadata,
    )
    .map_err(|_| "cannot install lazy namespace metadata".to_string())?;

    // Installation rewrites the build-time path to this library directory.
    let path = heap.alloc(RObject::String(vec![interner.intern_string(dir)]));
    env::define(heap, metadata, interner.intern_symbol("path"), path)
        .map_err(|_| "cannot install lazy namespace path".to_string())?;

    let roots = heap.eval.eval_roots.frame();
    roots.protect(metadata);
    let exports_sym = interner.intern_symbol("exports");
    let exports = env::lookup_in_frame(heap, metadata, exports_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .unwrap_or(fallback_exports);
    roots.protect(exports);
    if env::lookup_in_frame(heap, metadata, exports_sym).is_none() {
        env::define(heap, metadata, exports_sym, exports)
            .map_err(|_| "cannot install lazy exports metadata".to_string())?;
    }
    let lazydata_sym = interner.intern_symbol("lazydata");
    let mut lazydata = env::lookup_in_frame(heap, metadata, lazydata_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })));
    if let Some(env_id) = lazydata {
        roots.protect(env_id);
    }

    install_database_promises(
        heap,
        interner,
        package,
        database_index,
        namespace,
        false,
        true,
    )?;

    // Sysdata extends the namespace itself after the code database, while
    // lazydata populates the separate metadata environment exactly as
    // loadNamespace arranges. Bindings in auxiliary databases fetch through
    // database-indexed hidden tokens so a name collision can never select the
    // code database's same-named record.
    let sysdata = format!("{dir}/R/sysdata");
    if vfile::file_exists(heap, &format!("{sysdata}.rdx"))
        && vfile::file_exists(heap, &format!("{sysdata}.rdb"))
    {
        let index = attach_database(heap, interner, package, namespace, &sysdata)?;
        install_database_promises(heap, interner, package, index, namespace, true, false)?;
    }
    let data = format!("{dir}/data/Rdata");
    if vfile::file_exists(heap, &format!("{data}.rdx"))
        && vfile::file_exists(heap, &format!("{data}.rdb"))
    {
        let data_env = lazydata.unwrap_or_else(|| {
            let created = env::new_environment(heap, ValueId::EMPTY_ENV);
            roots.protect(created);
            created
        });
        let index = attach_database(heap, interner, package, namespace, &data)?;
        install_database_promises(heap, interner, package, index, data_env, true, false)?;
        if lazydata.is_none() {
            env::define(heap, metadata, lazydata_sym, data_env)
                .map_err(|_| "cannot install lazydata metadata".to_string())?;
            lazydata = Some(data_env);
        }
    }

    if let Some(database) = heap
        .packages
        .namespace_runtime
        .get_mut(package)
        .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
    {
        // Touch the backing enum so future embedded databases share this
        // installation path rather than growing a parallel fetch lattice.
        let _ = &database.backing;
    }
    if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package) {
        runtime.exports_env = Some(exports);
        runtime.lazydata_env = lazydata;
    }
    Ok((metadata, exports, lazydata))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn enveloped(payload: &[u8], codec: u8, compressed: &[u8]) -> Vec<u8> {
        let mut out = (payload.len() as u32).to_be_bytes().to_vec();
        out.push(codec);
        out.extend_from_slice(compressed);
        out
    }

    #[test]
    fn bytecode_version_validation_reports_the_database_record_location() {
        use r_core::object::BytecodeChunk;
        let mut heap = r_core::heap::Heap::new();
        let mut names = SymbolInterner::new();
        heap.io.browser_files_enabled = true;
        let path = "pkg.rdb";
        for (words, problem) in [
            (vec![], "malformed bytecode without a version word"),
            (vec![8, 17, 1], "bytecode version 8"),
            (vec![43, 17, 1], "bytecode version 43"),
        ] {
            let bad = heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
                code: words.into_iter().flat_map(i32::to_le_bytes).collect(),
                constants: vec![ValueId::NIL],
            })));
            let nested = heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
                code: [12_i32, 17, 1]
                    .into_iter()
                    .flat_map(i32::to_le_bytes)
                    .collect(),
                constants: vec![ValueId::NIL, bad],
            })));
            let promise = heap.alloc(RObject::Promise {
                expr: bad,
                env: ValueId::GLOBAL_ENV,
                value: ValueId::UNBOUND,
            });
            for value in [bad, nested, promise] {
                let raw = gnuser::encode_rds(
                    &heap,
                    &names,
                    value,
                    gnuser::WireFormat::Xdr,
                    3,
                    &primitive_print_name,
                );
                let mut file = vec![0; 128];
                file.extend_from_slice(&raw);
                vfile::write_file(&mut heap, path, &file).unwrap();
                let error = decode_database_record(
                    &mut heap,
                    &mut names,
                    &LazyDatabaseBacking::SessionFile(path.to_owned()),
                    0,
                    (128, raw.len() as u32),
                    ValueId::GLOBAL_ENV,
                    &Default::default(),
                )
                .unwrap_err();
                assert!(
                    error.contains(&format!(
                        "'pkg.rdb' record at offset 128 length {}",
                        raw.len()
                    )),
                    "{error}"
                );
                assert!(error.contains(problem), "{error}");
                if !error.contains("malformed") {
                    assert!(error.contains("9..12"), "{error}");
                }
            }
        }
    }

    #[test]
    fn lazy_fetch_reads_one_browser_extent_and_restores_each_persistent_name() {
        let mut session = crate::session::Session::new();
        session.heap.io.browser_files_enabled = true;
        let marker = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
        let data = session.heap.alloc(RObject::Raw(vec![0; 16385]));
        let value = session
            .heap
            .alloc(RObject::List(vec![marker, marker, data]));
        let namer = |v| (v == marker).then(|| vec!["env".to_owned(), "key".to_owned()]);
        let wire = gnuser::encode_rds_with_persistent_namer(
            &session.heap,
            &session.interner,
            value,
            gnuser::WireFormat::Xdr,
            LAZY_DATABASE_SERIALIZE_VERSION,
            &primitive_print_name,
            Some(&namer),
        );
        for mode in 0..=3 {
            let record = compress_database_record(&wire, mode).unwrap();
            let mut database = vec![0; 7];
            database.extend_from_slice(&record);
            database.push(0);
            vfile::write_file(&mut session.heap, "fetch.rdb", &database).unwrap();
            let script = format!(
                r#"
                key <- c(7L, {}L)
                n <- 0L
                restore <- function(k) {{
                    stopifnot(identical(k,c("env","key")))
                    invisible(gc())
                    n <<- n+1L
                    n
                }}
                fetch <- function(h) lazyLoadDBfetch(key, "fetch.rdb", {mode}L, h)
                msg <- function(x) tryCatch(x,error=function(e)conditionMessage(e))
                stopifnot(identical(msg(fetch(NULL)), "no restore method available"))
                stopifnot(identical(msg(fetch(function(k)stop("hook failed"))),"hook failed"))
                result <- fetch(restore)
                stopifnot(identical(result,list(1L,2L,raw(16385))),identical(n,2L))
                stopifnot(identical(msg(lazyLoadDBfetch(c(7L,2147483647L),"fetch.rdb",{mode}L,restore)),
                                    "bad offset/length argument"), identical(n,2L))
            "#,
                record.len()
            );
            session.eval_script(&script).unwrap();
        }
    }

    #[test]
    fn lazy_fetch_reactivates_only_predecoded_bundled_namespaces() {
        let mut session = crate::session::Session::new();
        session.heap.io.browser_files_enabled = true;
        let mut writer = crate::session::Session::new();
        for name in ["stats4", "outside"] {
            let ns = if name == "stats4" {
                writer.heap.packages.namespace_runtime[name]
                    .namespace_env
                    .unwrap()
            } else {
                env::new_environment(&mut writer.heap, ValueId::EMPTY_ENV)
            };
            writer.heap.register_loaded_namespace(name, ns);
            let wire = gnuser::encode_rds_with_persistent_namer(
                &writer.heap,
                &writer.interner,
                ns,
                gnuser::WireFormat::Xdr,
                LAZY_DATABASE_SERIALIZE_VERSION,
                &primitive_print_name,
                None,
            );
            vfile::write_file(&mut session.heap, "namespace.rdb", &wire).unwrap();
            let fetch = format!(
                "lazyLoadDBfetch(c(0L, {}L), 'namespace.rdb', 0L, NULL)",
                wire.len()
            );
            assert!(!session.heap.packages.package_registry.contains_key(name));
            if name == "stats4" {
                session
                    .eval_script(&format!(
                        "ns <- {fetch}
                   stopifnot('stats4' %in% loadedNamespaces(), !'package:stats4' %in% search(),
                             identical(ns, asNamespace('stats4')))"
                    ))
                    .unwrap();
            } else {
                vfile::browser_create_dir(&mut session.heap, "/lib/outside/R", true).unwrap();
                vfile::write_file(
                    &mut session.heap,
                    "/lib/outside/DESCRIPTION",
                    b"Package: outside\nVersion: 1.0\n",
                )
                .unwrap();
                vfile::write_file(&mut session.heap, "/lib/outside/NAMESPACE", b"export(x)\n")
                    .unwrap();
                vfile::write_file(&mut session.heap, "/lib/outside/R/a.R", b"x <- 1\n").unwrap();
                session
                    .eval_script(&format!(
                        r#"
                    .libPaths('/lib')
                    stopifnot('/lib' %in% .libPaths())
                    msg <- tryCatch({fetch}, error=conditionMessage)
                    stopifnot(identical(msg, "lazy-load database 'namespace.rdb' is corrupt"),
                              !'outside' %in% loadedNamespaces())
                    # Explicit loading follows ordinary package policy. Only
                    # now may the same serialized reference resolve.
                    stopifnot(outside::x == 1, identical({fetch}, asNamespace('outside')))
                "#
                    ))
                    .unwrap();
            }
        }
    }

    #[test]
    fn lazy_fetch_admits_encoded_bytes_before_reading_a_record() {
        let mut heap = r_core::heap::Heap::new();
        let mut interner = SymbolInterner::new();
        heap.io.browser_files_enabled = true;
        vfile::write_file(&mut heap, "record.rdb", &[0; 128]).unwrap();
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + 127);
        let result = fetch_record(
            &mut heap,
            &mut interner,
            "record.rdb",
            (0, 128),
            1,
            ValueId::NIL,
            ValueId::EMPTY_ENV,
        );
        assert!(matches!(
            result,
            Err(r_core::eval::RSignal::Error(
                r_core::eval::EvalError::TypeError("memory limit exceeded")
            ))
        ));
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn gnu_codec_footers_and_extents_are_verified_before_persistent_restore() {
        // Pinned GNU .Internal(lazyLoadDBinsertValue(x,file,0L,mode,hook)),
        // x=list(new.env(parent=emptyenv()),raw(16385)), hook=function(e) "marker".
        let mut heap = r_core::heap::Heap::new();
        let mut names = SymbolInterner::new();
        let marker = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let calls = std::cell::Cell::new(0);
        let resolver = |keys: &[String]| {
            assert_eq!(keys, ["marker"]);
            calls.set(calls.get() + 1);
            Some(marker)
        };
        for (mode, hex) in [
            (
                1,
                concat!(
                    "00004045789cedc63b0e82001045d187e08fd6c64db8078d153521b1a5a022366cded649",
                    "5c84cd39c99bb9af3e499bee58775f99d334de1ee37318aa2fb55ded939f265dcef50fef",
                    "795b97adea9adc9b00000000000000000000000000000000fff705698e06ba"
                ),
            ),
            (
                2,
                concat!(
                    "0000404532425a68393141592653596ee853cf0000a07f80fff008400002000268200a40",
                    "220a10000088200054254d101a00d1b287a824926803d2000657fc260011778bb713860c",
                    "9004991a321017bc0932101494482249064150ea39ab32b3bd3d77d60007e2ee48a70a12",
                    "0ddd0a79e0"
                ),
            ),
            (
                3,
                concat!(
                    "000040455ae0404400695d002c027c19f9aff41d536a456d2f8642f74c1419546b8b0d99",
                    "b20220db5a620c62ffbb07883571b5ede2336fb862cde6378e623eda12c6ade18b449516",
                    "e2c269d8016cc7ad805bf7879b48b43b59835f6b34ea3739b946c340b536f2d36ac79911",
                    "21acf7bc0c8a07fb0000"
                ),
            ),
        ] {
            let mut bytes: Vec<_> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let decode =
                |heap: &mut r_core::heap::Heap, names: &mut SymbolInterner, bytes: &[u8]| {
                    record_envelope(bytes, mode).unwrap().decode(
                        heap,
                        names,
                        ValueId::EMPTY_ENV,
                        Some(gnuser::PersistentRestore::Lookup(&resolver)),
                    )
                };
            calls.set(0);
            let before = heap.live_count();
            for cut in [1, bytes.len() / 2] {
                assert!(
                    decode(&mut heap, &mut names, &bytes[..bytes.len() - cut]).is_err(),
                    "mode {mode}, cut {cut}"
                );
            }
            let size = u32::from_be_bytes(bytes[..4].try_into().unwrap());
            for bad in [0, size - 1, size + 1, u32::MAX] {
                bytes[..4].copy_from_slice(&bad.to_be_bytes());
                assert!(decode(&mut heap, &mut names, &bytes).is_err());
            }
            assert_eq!(calls.get(), 0);
            assert_eq!(heap.live_count(), before);
            bytes[..4].copy_from_slice(&size.to_be_bytes());
            let (root, n) = decode(&mut heap, &mut names, &bytes).unwrap().unwrap();
            assert_eq!(n, size as usize);
            assert_eq!(calls.get(), 1);
            let Some(RObject::List(items)) = heap.object(root) else {
                panic!("expected a list")
            };
            assert_eq!(items[0], marker);
            assert!(
                matches!(heap.object(items[1]),Some(RObject::Raw(bytes)) if bytes.len()==16_385 && bytes.iter().all(|&b|b==0))
            );
        }
        assert!(record_envelope(&[0, 0, 0, 1, b'Z', 0], 2).is_none());
        assert!(record_envelope(&[0, 0, 0, 1, b'?', 0], 3).is_none());
        assert!(record_envelope(&[0, 0, 0, 1, b'0'], 3).is_none());
    }

    #[test]
    fn written_records_use_the_reader_compression_envelopes() {
        let payload = b"X\nwriter-payload-with-repetition repetition repetition";
        for compressed in 0..=3 {
            let record = compress_database_record(payload, compressed).expect("compress record");
            assert_eq!(
                decompress_record(&record, compressed).as_deref(),
                Some(payload.as_slice()),
                "compression generation {compressed}"
            );
        }
        assert!(compress_database_record(payload, 4).is_err());
    }

    fn global_binding(session: &mut crate::session::Session, name: &str) -> ValueId {
        let sym = session.interner.intern_symbol(name);
        env::lookup_in_frame(&session.heap, session.global_env, sym)
            .unwrap_or_else(|| panic!("missing global binding '{name}'"))
            .value
    }

    #[test]
    fn written_database_roundtrips_persistent_cycles_promises_and_srcrefs_through_reader() {
        let mut session = crate::session::Session::new();
        session
            .eval_script(
                r#"
shared_env <- new.env(parent=globalenv())
shared_env$mul <- 21L
make_pair <- function(x) x * mul
environment(make_pair) <- shared_env
cycle_a <- new.env(parent=emptyenv())
cycle_b <- new.env(parent=emptyenv())
cycle_a$peer <- cycle_b
cycle_b$peer <- cycle_a
attr_carrier <- structure(1, meta=shared_env)
answer <- 42L
delayedAssign("later", 40 + 2)
parsed <- parse(text="a <- 1\na", keep.source=TRUE)
"#,
            )
            .expect("writer fixture evaluates");
        let names = [
            "answer",
            "make_pair",
            "shared_env",
            "cycle_a",
            "attr_carrier",
            "later",
            "parsed",
        ];
        let mut variables: Vec<(String, ValueId)> = Vec::new();
        for name in names {
            let value = global_binding(&mut session, name);
            variables.push((name.to_string(), value));
        }
        let archive = write_database(&mut session.heap, &mut session.interner, &variables, 1)
            .expect("write lazy database");
        assert_eq!(archive.variables.len(), variables.len());
        assert!(archive.references.len() >= 4, "{:?}", archive.references);
        assert!(
            archive
                .references
                .iter()
                .any(|(_, reference)| matches!(reference, LazyReferenceKey::Split { lazy, .. } if lazy.contains_key("lines"))),
            "srcfile lines must split into lazyKeys: {:?}",
            archive.references
        );
        for (_, (offset, length)) in &archive.variables {
            assert!(
                usize::try_from(*offset + *length).expect("range") <= archive.rdb.len(),
                "variable range inside rdb"
            );
        }

        let root = std::env::temp_dir().join(format!(
            "rport-lazyload-writer-unit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("temporary directory");
        let filebase = root.join("probe").to_string_lossy().to_string();
        store_database(&mut session.heap, &filebase, &archive).expect("store archive");
        let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
        attach_database(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            namespace,
            &filebase,
        )
        .expect("attach written database");

        let loaded_closure = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "make_pair",
        )
        .expect("load closure");
        let loaded_shared = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "shared_env",
        )
        .expect("load shared environment");
        let Some(RObject::Closure {
            env: closure_env, ..
        }) = session.heap.object(loaded_closure)
        else {
            panic!("make_pair did not decode as a closure");
        };
        assert_eq!(
            *closure_env, loaded_shared,
            "cross-record environment identity"
        );

        let cycle = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "cycle_a",
        )
        .expect("load cyclic environment");
        let peer_sym = session.interner.intern_symbol("peer");
        let peer = env::lookup_in_frame(&session.heap, cycle, peer_sym)
            .expect("cycle peer")
            .value;
        let peer_peer = env::lookup_in_frame(&session.heap, peer, peer_sym)
            .expect("cycle peer inverse")
            .value;
        assert_eq!(peer_peer, cycle, "cyclic environment identity closes");

        let carrier = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "attr_carrier",
        )
        .expect("load attribute carrier");
        assert_eq!(
            r_core::attrib::get_attrib(&session.heap, &session.interner, carrier, "meta"),
            Some(loaded_shared),
            "environment attributes use the same persistent identity"
        );

        let later = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "later",
        )
        .expect("load serialized promise");
        assert!(
            matches!(session.heap.object(later), Some(RObject::Real(values)) if values == &vec![42.0]),
            "serialized promise force result"
        );

        let parsed = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "writeprobe",
            "parsed",
        )
        .expect("load parsed expression");
        let srcfile =
            r_core::attrib::get_attrib(&session.heap, &session.interner, parsed, "srcfile")
                .expect("srcfile attribute");
        assert!(matches!(
            session.heap.object(srcfile),
            Some(RObject::Environment { .. })
        ));
        let lines_sym = session.interner.intern_symbol("lines");
        let lines = env::lookup_in_frame(&session.heap, srcfile, lines_sym)
            .expect("split lines binding")
            .value;
        assert!(
            matches!(session.heap.object(lines), Some(RObject::Promise { .. })),
            "split srcfile lines stay lazy"
        );
        let lines = force_if_promise(&mut session.heap, &mut session.interner, lines)
            .expect("force split lines");
        assert!(matches!(
            session.heap.object(lines),
            Some(RObject::String(items)) if items.len() == 2
        ));

        let loaded_sym = session.interner.intern_symbol("loaded_make_pair");
        env::define(
            &mut session.heap,
            session.global_env,
            loaded_sym,
            loaded_closure,
        )
        .expect("install loaded closure");
        session
            .eval_script("invisible(gc()); stopifnot(loaded_make_pair(2) == 42)")
            .expect("loaded closure evaluates");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lazy_record_compression_lattice_covers_zlib_bzip2_lzma2_and_stored_fallbacks() {
        let payload = b"X\nserialized-payload-with-repetition repetition repetition";
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(payload).expect("zlib write");
        let zlib = encoder.finish().expect("zlib finish");
        let mut zrecord = (payload.len() as u32).to_be_bytes().to_vec();
        zrecord.extend_from_slice(&zlib);
        assert_eq!(
            decompress_record(&zrecord, 1).as_deref(),
            Some(payload.as_slice())
        );
        // Type 2/3 share the five-byte length+codec envelope.
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
        bz.write_all(payload).expect("bzip2 write");
        let bz = bz.finish().expect("bzip2 finish");
        assert_eq!(
            decompress_record(&enveloped(payload, b'2', &bz), 2).as_deref(),
            Some(payload.as_slice())
        );

        let mut lzma =
            lzma_rust2::Lzma2Writer::new(Vec::new(), lzma_rust2::Lzma2Options::with_preset(6));
        lzma.write_all(payload).expect("lzma2 write");
        let lzma = lzma.finish().expect("lzma2 finish");
        assert_eq!(
            decompress_record(&enveloped(payload, b'Z', &lzma), 3).as_deref(),
            Some(payload.as_slice())
        );

        for (tag, bytes) in [
            (b'1', &zlib[..]),
            (b'2', &bz),
            (b'Z', &lzma),
            (b'0', payload),
        ] {
            let mut record = enveloped(payload, tag, bytes);
            for size in [0, payload.len() as u32 - 1, u32::MAX] {
                record[..4].copy_from_slice(&size.to_be_bytes());
                assert!(decompress_record(&record, 3).is_none());
            }
        }

        // Compression writers may decline expansion and store plaintext after
        // a type-zero marker in both the bzip2 and xz lattice generations.
        for compressed in [2, 3] {
            assert_eq!(
                decompress_record(&enveloped(payload, b'0', payload), compressed).as_deref(),
                Some(payload.as_slice())
            );
        }
    }

    #[test]
    fn installed_package_reader_admits_compressed_records_before_allocation_and_recovers() {
        let mut session = crate::session::Session::new();
        vfile::enable_browser_files(&mut session.heap);
        vfile::browser_create_dir(&mut session.heap, "/pkg/R", true).expect("create /pkg/R");
        // Build an incompressible raw payload so the compressed .rdb record
        // itself is large enough to exceed a tight session memory cap.
        let mut raw = Vec::with_capacity(64 * 1024);
        let mut state: u32 = 0x1234_5678;
        for _ in 0..(64 * 1024) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            raw.push((state >> 24) as u8);
        }
        let big = session.heap.alloc(RObject::Raw(raw));
        let archive = write_database(
            &mut session.heap,
            &mut session.interner,
            &[("big_blob".to_string(), big)],
            3,
        )
        .expect("write db");
        assert!(
            archive.rdb.len() > 32 * 1024,
            "compressed record must be large enough to test pre-read admission"
        );
        store_database(&mut session.heap, "/pkg/R/budgetpkg", &archive).expect("store db");

        let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
        attach_database(
            &mut session.heap,
            &mut session.interner,
            "budgetpkg",
            namespace,
            "/pkg/R/budgetpkg",
        )
        .expect("attach db");

        let baseline = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(baseline + 4096);
        let err = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "budgetpkg",
            "big_blob",
        )
        .expect_err("oversize compressed record must be rejected before allocation");
        assert!(
            err.contains("memory limit exceeded"),
            "unexpected err: {err}"
        );
        assert!(
            !session.heap.limits.memory_cap_tripped,
            "pre-read budget denial must not trip sticky allocation flag"
        );

        session.heap.limits.memory_cap_bytes = Some(baseline + 8 * 1024 * 1024);
        let loaded = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "budgetpkg",
            "big_blob",
        )
        .expect("same database recovers once budget is raised");
        assert!(matches!(
            session.heap.object(loaded),
            Some(RObject::Raw(bytes)) if bytes.len() == 64 * 1024
        ));
    }

    #[test]
    fn failed_shared_environment_decode_does_not_mark_reference_materialized() {
        let mut session = crate::session::Session::new();
        vfile::enable_browser_files(&mut session.heap);
        vfile::browser_create_dir(&mut session.heap, "/pkg/R", true).expect("create /pkg/R");
        session
            .eval_script(
                r#"
                src <- new.env(parent = emptyenv())
                shared <- new.env(parent = emptyenv())
                # Put a large incompressible vector inside the shared env so
                # decoding the reference itself exceeds a tight memory cap.
                shared$secret <- 42L
                shared$payload <- as.raw(((seq_len(40000L) * 1103515245L + 12345L) %% 256L))
                src$holder <- shared
                src$reader <- local({
                    e <- shared
                    function() e$secret
                })
                "#,
            )
            .expect("prepare shared-env source");
        let holder_sym = session.interner.intern_symbol("holder");
        let reader_sym = session.interner.intern_symbol("reader");
        let src_sym = session.interner.intern_symbol("src");
        let src = env::lookup_in_frame(&session.heap, session.global_env, src_sym)
            .expect("src env")
            .value;
        let holder_val = env::lookup_in_frame(&session.heap, src, holder_sym)
            .expect("holder")
            .value;
        let reader_val = env::lookup_in_frame(&session.heap, src, reader_sym)
            .expect("reader")
            .value;
        let archive = write_database(
            &mut session.heap,
            &mut session.interner,
            &[
                ("holder".to_string(), holder_val),
                ("reader".to_string(), reader_val),
            ],
            3,
        )
        .expect("write db");
        assert!(
            !archive.references.is_empty(),
            "database must emit at least one persistent shared environment reference"
        );
        store_database(&mut session.heap, "/pkg/R/refpkg", &archive).expect("store db");

        let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
        attach_database(
            &mut session.heap,
            &mut session.interner,
            "refpkg",
            namespace,
            "/pkg/R/refpkg",
        )
        .expect("attach db");

        // Reject while decoding the shared environment reference record: the
        // small holder record decodes, then ensure_database_reference_materialized
        // hits the cap while decoding the large shared environment record.
        let baseline = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(baseline + 1024);
        let err = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "refpkg",
            "holder",
        )
        .expect_err("shared env decode must fail under tight budget");
        assert!(
            err.contains("memory limit exceeded"),
            "unexpected err: {err}"
        );

        let materialized_after_fail = session
            .heap
            .packages
            .namespace_runtime
            .get("refpkg")
            .and_then(|rt| rt.lazy_databases.first())
            .map(|db| db.materialized_references.len())
            .unwrap_or(usize::MAX);
        assert_eq!(
            materialized_after_fail, 0,
            "failed decode must not mark shared environment as materialized"
        );

        // Raise budget and retry: the shared environment must now materialize
        // with its bindings intact.
        session.heap.limits.memory_cap_bytes = Some(baseline + 8 * 1024 * 1024);
        let holder = load_database_variable_result(
            &mut session.heap,
            &mut session.interner,
            "refpkg",
            "holder",
        )
        .expect("retry succeeds once budget allows decoding shared env");
        let secret_sym = session.interner.intern_symbol("secret");
        let secret = env::lookup_in_frame(&session.heap, holder, secret_sym)
            .expect("shared environment binding must be populated on retry")
            .value;
        assert!(matches!(
            session.heap.object(secret),
            Some(RObject::Integer(vals)) if vals == &vec![42]
        ));
    }

    #[test]
    fn install_namespace_database_retains_freshly_created_lazydata_environment() {
        let mut session = crate::session::Session::new();
        vfile::enable_browser_files(&mut session.heap);
        vfile::browser_create_dir(&mut session.heap, "/lib/freshld/R", true).expect("create R dir");
        vfile::browser_create_dir(&mut session.heap, "/lib/freshld/data", true)
            .expect("create data dir");
        session
            .eval_script(
                r#"
                code_src <- new.env(parent = emptyenv())
                meta <- new.env(parent = emptyenv())
                exps <- new.env(parent = emptyenv())
                exps$greet <- "greet"
                meta$exports <- exps
                # Deliberately omit meta$lazydata so install_namespace_database
                # must create a fresh lazydata environment when data/Rdata exists.
                code_src$.__NAMESPACE__. <- meta
                code_src$greet <- function() "hi"

                data_src <- new.env(parent = emptyenv())
                data_src$fresh_dataset <- c(7L, 8L, 9L)
                "#,
            )
            .expect("prepare code and lazydata envs");
        let code_sym = session.interner.intern_symbol("code_src");
        let code_src = env::lookup_in_frame(&session.heap, session.global_env, code_sym)
            .expect("code_src")
            .value;
        let meta_sym = session.interner.intern_symbol(".__NAMESPACE__.");
        let greet_sym = session.interner.intern_symbol("greet");
        let meta_val = env::lookup_in_frame(&session.heap, code_src, meta_sym)
            .expect(".__NAMESPACE__.")
            .value;
        let greet_val = env::lookup_in_frame(&session.heap, code_src, greet_sym)
            .expect("greet")
            .value;
        let data_sym = session.interner.intern_symbol("data_src");
        let data_src = env::lookup_in_frame(&session.heap, session.global_env, data_sym)
            .expect("data_src")
            .value;
        let ds_sym = session.interner.intern_symbol("fresh_dataset");
        let ds_val = env::lookup_in_frame(&session.heap, data_src, ds_sym)
            .expect("fresh_dataset")
            .value;

        let code_db = write_database(
            &mut session.heap,
            &mut session.interner,
            &[
                (".__NAMESPACE__.".to_string(), meta_val),
                ("greet".to_string(), greet_val),
            ],
            1,
        )
        .expect("code db");
        let data_db = write_database(
            &mut session.heap,
            &mut session.interner,
            &[("fresh_dataset".to_string(), ds_val)],
            1,
        )
        .expect("data db");
        store_database(&mut session.heap, "/lib/freshld/R/freshld", &code_db)
            .expect("store code db");
        store_database(&mut session.heap, "/lib/freshld/data/Rdata", &data_db)
            .expect("store data db");
        vfile::write_file(
            &mut session.heap,
            "/lib/freshld/DESCRIPTION",
            b"Package: freshld\nVersion: 0.1.0\nLazyData: true\n",
        )
        .expect("write DESCRIPTION");
        vfile::write_file(
            &mut session.heap,
            "/lib/freshld/NAMESPACE",
            b"export(greet)\n",
        )
        .expect("write NAMESPACE");

        session
            .eval_script(
                r#"
                .libPaths("/lib")
                gctorture(TRUE)
                library(freshld)
                gctorture(FALSE)
                ld <- getNamespaceInfo("freshld", "lazydata")
                stopifnot(is.environment(ld))
                stopifnot(identical(freshld::fresh_dataset, c(7L, 8L, 9L)))
                stopifnot(identical(fresh_dataset, c(7L, 8L, 9L)))
                data(fresh_dataset, package = "freshld")
                stopifnot(identical(fresh_dataset, c(7L, 8L, 9L)))
                stopifnot(identical(greet(), "hi"))
                "#,
            )
            .expect("freshly created lazydata environment must survive and expose datasets");

        let runtime_ld = session
            .heap
            .packages
            .namespace_runtime
            .get("freshld")
            .and_then(|rt| rt.lazydata_env);
        assert!(
            runtime_ld.is_some(),
            "NamespaceRuntime::lazydata_env must retain the freshly created lazydata environment"
        );
    }
}
