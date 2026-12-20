use super::codec::compress_database_record;
use super::discovery::{
    attribute_entries, discover_persistent_environments, environment_binding_entries,
    split_lazy_binding_names,
};
use super::{LAZY_DATABASE_SERIALIZE_VERSION, RecordInventory};
use r_core::heap::LazyReferenceKey;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::{env, gnuser, vfile};
use std::io::Write;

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
    let is_s4 = heap.get(environment).is_some_and(|slot| slot.flags.s4());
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

pub(super) fn primitive_print_name(id: r_core::primitive_ids::PrimitiveId) -> Option<String> {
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

/// Store a complete archive through the session vfile layer. The data file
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
