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
use std::io::Read;

pub(crate) type RecordInventory = std::collections::HashMap<String, (u32, u32)>;

const GNU_BC_MIN_VERSION: i32 = 9;
const GNU_BC_VERSION: i32 = 12;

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

fn gunzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .ok()?;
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
    let plain = gunzip(bytes)?;
    let (root, _) = gnuser::decode_rds(
        heap,
        interner,
        &plain,
        default_env,
        &crate::primitives::primitive_id_for_name,
    )?;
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

fn inflate_zlib_record(record: &[u8], prefix: usize) -> Option<Vec<u8>> {
    let expected = u32::from_be_bytes(record.get(..4)?.try_into().ok()?) as usize;
    let compressed = record.get(prefix..)?;
    let mut out = Vec::with_capacity(expected);
    flate2::read::ZlibDecoder::new(compressed)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() == expected).then_some(out)
}

fn inflate_bzip2_record(record: &[u8], prefix: usize) -> Option<Vec<u8>> {
    let expected = u32::from_be_bytes(record.get(..4)?.try_into().ok()?) as usize;
    let compressed = record.get(prefix..)?;
    let mut out = Vec::with_capacity(expected);
    bzip2::read::BzDecoder::new(compressed)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() == expected).then_some(out)
}

fn inflate_lzma2_record(record: &[u8], prefix: usize) -> Option<Vec<u8>> {
    let expected = u32::from_be_bytes(record.get(..4)?.try_into().ok()?) as usize;
    let compressed = record.get(prefix..)?;
    let mut out = Vec::with_capacity(expected);
    lzma_rust2::Lzma2Reader::new(compressed, lzma_rust2::LzmaOptions::DICT_SIZE_DEFAULT, None)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() == expected).then_some(out)
}

/// Inflate one raw `.rdb` record exactly as R_decompress1/2/3 arrange. The
/// four system-independent length bytes are part of compressed records and
/// are included in the index length; uncompressed records have no envelope.
fn decompress_record(record: &[u8], compressed: i32) -> Option<Vec<u8>> {
    match compressed {
        0 => Some(record.to_vec()),
        1 => inflate_zlib_record(record, 4),
        2 | 3 => {
            let expected = u32::from_be_bytes(record.get(..4)?.try_into().ok()?) as usize;
            match *record.get(4)? {
                b'0' => {
                    let out = record.get(5..)?.to_vec();
                    (out.len() == expected).then_some(out)
                }
                b'1' => inflate_zlib_record(record, 5),
                b'2' => inflate_bzip2_record(record, 5),
                b'Z' if compressed == 3 => inflate_lzma2_record(record, 5),
                _ => None,
            }
        }
        _ => None,
    }
}

fn database_parts(
    heap: &r_core::heap::Heap,
    package: &str,
    name: &str,
) -> Option<(usize, LazyDatabaseBacking, i32, (u32, u32), ValueId)> {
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

fn bytecode_version_error(
    heap: &r_core::heap::Heap,
    root: ValueId,
    path: &str,
    pair: (u32, u32),
) -> Option<String> {
    fn visit(
        heap: &r_core::heap::Heap,
        value: ValueId,
        seen: &mut std::collections::HashSet<ValueId>,
        bad: &mut Option<(bool, i32)>,
    ) {
        if value.is_sentinel() || !seen.insert(value) || bad.is_some() {
            return;
        }
        let attrib = heap
            .get(value)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let body = heap.object(value).cloned();
        match body {
            Some(RObject::Bytecode(chunk)) => {
                let version = chunk
                    .code
                    .get(..4)
                    .and_then(|word| word.try_into().ok().map(i32::from_le_bytes));
                match version {
                    Some(GNU_BC_MIN_VERSION..=GNU_BC_VERSION) => {}
                    Some(version) => {
                        *bad = Some((false, version));
                        return;
                    }
                    None => {
                        *bad = Some((true, 0));
                        return;
                    }
                }
                for constant in chunk.constants.iter().copied() {
                    visit(heap, constant, seen, bad);
                }
            }
            Some(RObject::Closure { formals, body, .. }) => {
                visit(heap, formals, seen, bad);
                visit(heap, body, seen, bad);
                // Deserialized compiled closures execute constant zero while the
                // BCODESXP object itself rides this side-table edge exactly as
                // GNU's BODY slot does; validate that original object too.
                if let Some(compiled) = heap.compiled_body(value) {
                    visit(heap, compiled, seen, bad);
                }
            }
            Some(RObject::Pairlist { car, cdr, tag })
            | Some(RObject::Language { car, cdr, tag }) => {
                visit(heap, car, seen, bad);
                visit(heap, cdr, seen, bad);
                visit(heap, tag, seen, bad);
            }
            Some(RObject::List(items)) | Some(RObject::Expression(items)) => {
                for item in items {
                    visit(heap, item, seen, bad);
                }
            }
            Some(RObject::Promise { expr, env, value }) => {
                visit(heap, expr, seen, bad);
                visit(heap, value, seen, bad);
                // The promise environment is object identity, not serialized
                // record content; persistent environment records validate their
                // own payloads when materialized.
                let _ = env;
            }
            Some(RObject::External(payload)) => {
                if let Some(pointer) = payload.downcast_ref::<r_core::object::ExternalPointer>() {
                    visit(heap, pointer.protected, seen, bad);
                    visit(heap, pointer.tag, seen, bad);
                }
            }
            Some(RObject::WeakRef {
                key,
                value: weak_value,
                finalizer,
                ..
            }) => {
                visit(heap, key, seen, bad);
                visit(heap, weak_value, seen, bad);
                visit(heap, finalizer, seen, bad);
            }
            _ => {}
        }
        if attrib != ValueId::NIL {
            visit(heap, attrib, seen, bad);
        }
    }

    let mut bad = None;
    visit(heap, root, &mut std::collections::HashSet::new(), &mut bad);
    bad.map(|(malformed, version)| {
        if malformed {
            format!(
                "lazy-load database '{path}' record at offset {} length {} contains malformed bytecode without a version word",
                pair.0, pair.1
            )
        } else {
            format!(
                "lazy-load database '{path}' record at offset {} length {} contains bytecode version {version}, outside the pinned GNU range {GNU_BC_MIN_VERSION}..{GNU_BC_VERSION}",
                pair.0, pair.1
            )
        }
    })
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
    let raw = vfile::read_file_at(
        heap,
        path,
        usize::try_from(pair.0).map_err(|_| "lazy database offset overflow".to_string())?,
        usize::try_from(pair.1).map_err(|_| "lazy database length overflow".to_string())?,
    )
    .map_err(|error| {
        format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: {error}",
            pair.0, pair.1
        )
    })?;
    let plain = decompress_record(&raw, compressed)
        .ok_or_else(|| format!("lazy-load database '{path}' record at offset {} length {} has invalid compression envelope", pair.0, pair.1))?;
    let encountered = std::cell::RefCell::new(Vec::new());
    let resolver = |names: &[String]| {
        let [key] = names else {
            return None;
        };
        encountered.borrow_mut().push(key.clone());
        placeholders.get(key).copied()
    };
    let Some((value, _)) = gnuser::decode_rds_with_persistent_resolver(
        heap,
        interner,
        &plain,
        default_env,
        &crate::primitives::primitive_id_for_name,
        Some(&resolver),
    ) else {
        return Err(format!(
            "lazy-load database '{path}' record at offset {} length {} is not a valid GNU serialization stream",
            pair.0, pair.1
        ));
    };
    // GNU admits/rejects bytecode while unserializing, before lazyLoadDBfetch
    // forces a promise-shaped root. Keep that ordering so an incompatible
    // record cannot produce evaluation side effects before its diagnostic.
    if let Some(error) = bytecode_version_error(heap, value, path, pair) {
        return Err(error);
    }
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
/// over one identity rather than recursing forever.
fn ensure_database_reference_materialized(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    database_index: usize,
    key: &str,
) -> Result<ValueId, String> {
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
        if let Some(database) = heap
            .packages
            .namespace_runtime
            .get_mut(package)
            .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
        {
            database.materialized_references.insert(current.clone());
        }
        let placeholders = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.lazy_databases.get(database_index))
            .map(|database| database.reference_envs.clone())
            .unwrap_or_default();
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
        for dependency in encountered {
            if queued.insert(dependency.clone()) {
                queue.push(dependency);
            }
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
    let index_bytes = vfile::read_file(heap, &index_path)
        .map_err(|error| format!("cannot read lazy-load index '{index_path}': {error}"))?;
    let (variables, references, compressed) =
        decode_database_index(heap, interner, &index_bytes, namespace)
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

    let exports_sym = interner.intern_symbol("exports");
    let exports = env::lookup_in_frame(heap, metadata, exports_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .unwrap_or(fallback_exports);
    if env::lookup_in_frame(heap, metadata, exports_sym).is_none() {
        env::define(heap, metadata, exports_sym, exports)
            .map_err(|_| "cannot install lazy exports metadata".to_string())?;
    }
    let lazydata_sym = interner.intern_symbol("lazydata");
    let lazydata = env::lookup_in_frame(heap, metadata, lazydata_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })));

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
        let data_env = lazydata.unwrap_or_else(|| env::new_environment(heap, ValueId::EMPTY_ENV));
        let index = attach_database(heap, interner, package, namespace, &data)?;
        install_database_promises(heap, interner, package, index, data_env, true, false)?;
        if lazydata.is_none() {
            env::define(heap, metadata, lazydata_sym, data_env)
                .map_err(|_| "cannot install lazydata metadata".to_string())?;
        }
        if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package) {
            runtime.lazydata_env = Some(data_env);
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
        let mut heap = r_core::heap::Heap::new();
        let mut code = Vec::new();
        code.extend_from_slice(&13i32.to_le_bytes());
        let bytecode = heap.alloc(RObject::Bytecode(std::rc::Rc::new(
            r_core::object::BytecodeChunk {
                code,
                constants: Vec::new(),
            },
        )));
        let error = bytecode_version_error(&heap, bytecode, "/lib/pkg/R/pkg.rdb", (128, 44))
            .expect("unsupported bytecode version");
        assert!(error.contains("/lib/pkg/R/pkg.rdb"), "{error}");
        assert!(error.contains("offset 128 length 44"), "{error}");
        assert!(error.contains("bytecode version 13"), "{error}");
        assert!(error.contains("9..12"), "{error}");

        let mut heap = r_core::heap::Heap::new();
        let malformed = heap.alloc(RObject::Bytecode(std::rc::Rc::new(
            r_core::object::BytecodeChunk {
                code: vec![1, 2],
                constants: Vec::new(),
            },
        )));
        let error = bytecode_version_error(&heap, malformed, "/lib/pkg/R/pkg.rdb", (0, 2))
            .expect("malformed bytecode");
        assert!(error.contains("malformed bytecode"), "{error}");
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

        // Compression writers may decline expansion and store plaintext after
        // a type-zero marker in both the bzip2 and xz lattice generations.
        for compressed in [2, 3] {
            assert_eq!(
                decompress_record(&enveloped(payload, b'0', payload), compressed).as_deref(),
                Some(payload.as_slice())
            );
        }
    }
}
