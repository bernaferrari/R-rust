use std::io::Read;

use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

/// One baked package database and its registration metadata.
pub struct PackageAsset {
    pub name: &'static str,
    pub index: &'static [u8],
    pub database: &'static [u8],
    pub exports: &'static [u8],
    pub imports: Option<&'static [u8]>,
    pub s3methods: &'static [u8],
}

// Keep the original index on every target. Compact builds replace only
// the record storage, including the optional browser tools overlay.
macro_rules! database {
    ($name:literal, $original:expr) => {{
        #[cfg(feature = "compact-packages")]
        {
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".rpk"))
        }
        #[cfg(not(feature = "compact-packages"))]
        {
            include_bytes!($original)
        }
    }};
}

/// The package set whose lazy databases ship in the pinned conversion.
/// stats4 and tools are registered exactly as the existing export-manifest
/// arrangement does, even though they are not default search-path packages.
pub static PACKAGE_ASSETS: &[PackageAsset] = &[
    PackageAsset {
        name: "stats",
        index: include_bytes!("../assets/packages/stats/index.rds"),
        database: database!("stats", "../assets/packages/stats/stats.rdb"),
        exports: include_bytes!("../assets/packages/stats/exports.rds"),
        imports: Some(include_bytes!("../assets/packages/stats/imports.rds")),
        s3methods: include_bytes!("../assets/packages/stats/S3methods.rds"),
    },
    PackageAsset {
        name: "utils",
        index: include_bytes!("../assets/packages/utils/index.rds"),
        database: database!("utils", "../assets/packages/utils/utils.rdb"),
        exports: include_bytes!("../assets/packages/utils/exports.rds"),
        imports: None,
        s3methods: include_bytes!("../assets/packages/utils/S3methods.rds"),
    },
    PackageAsset {
        name: "graphics",
        index: include_bytes!("../assets/packages/graphics/index.rds"),
        database: database!("graphics", "../assets/packages/graphics/graphics.rdb"),
        exports: include_bytes!("../assets/packages/graphics/exports.rds"),
        imports: Some(include_bytes!("../assets/packages/graphics/imports.rds")),
        s3methods: include_bytes!("../assets/packages/graphics/S3methods.rds"),
    },
    PackageAsset {
        name: "grDevices",
        index: include_bytes!("../assets/packages/grDevices/index.rds"),
        database: database!("grDevices", "../assets/packages/grDevices/grDevices.rdb"),
        exports: include_bytes!("../assets/packages/grDevices/exports.rds"),
        imports: None,
        s3methods: include_bytes!("../assets/packages/grDevices/S3methods.rds"),
    },
    PackageAsset {
        name: "methods",
        index: include_bytes!("../assets/methods/index.rds"),
        database: database!("methods", "../assets/methods/methods.rdb"),
        exports: include_bytes!("../assets/methods/exports.rds"),
        imports: None,
        s3methods: include_bytes!("../assets/methods/S3methods.rds"),
    },
    PackageAsset {
        name: "stats4",
        index: include_bytes!("../assets/packages/stats4/index.rds"),
        database: database!("stats4", "../assets/packages/stats4/stats4.rdb"),
        exports: include_bytes!("../assets/packages/stats4/exports.rds"),
        imports: Some(include_bytes!("../assets/packages/stats4/imports.rds")),
        s3methods: include_bytes!("../assets/packages/stats4/S3methods.rds"),
    },
    PackageAsset {
        name: "tools",
        #[cfg(all(target_arch = "wasm32", feature = "browser-analysis-tools"))]
        index: include_bytes!("../assets/packages/tools/browser-analysis/index.rds"),
        #[cfg(all(target_arch = "wasm32", feature = "browser-analysis-tools"))]
        database: database!("tools", concat!(env!("OUT_DIR"), "/tools-analysis.rdb")),
        #[cfg(not(all(target_arch = "wasm32", feature = "browser-analysis-tools")))]
        index: include_bytes!("../assets/packages/tools/index.rds"),
        #[cfg(not(all(target_arch = "wasm32", feature = "browser-analysis-tools")))]
        database: database!("tools", "../assets/packages/tools/tools.rdb"),
        exports: include_bytes!("../assets/packages/tools/exports.rds"),
        imports: None,
        s3methods: include_bytes!("../assets/packages/tools/S3methods.rds"),
    },
];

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
    #[cfg(feature = "compact-packages")]
    if database.starts_with(b"RPK2") {
        return super::compact::record(database, offset, size);
    }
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

pub(super) fn vector_elements(heap: &Heap, value: ValueId) -> Vec<ValueId> {
    match heap.object(value) {
        Some(RObject::List(items)) | Some(RObject::Expression(items)) => items.clone(),
        _ => Vec::new(),
    }
}

pub(super) fn string_elements(
    heap: &Heap,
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

pub(super) fn logical_true(heap: &Heap, value: ValueId) -> bool {
    matches!(
        heap.object(value),
        Some(RObject::Logical(items)) if items.first().copied().unwrap_or(0) != 0
    )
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

pub(super) fn decode_metadata_asset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Option<ValueId> {
    let frame = inflate_outer_gzip(bytes)?;
    r_core::rbg1::decode_rds(heap, interner, &frame, default_env)
}

pub(super) fn decode_export_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    default_env: ValueId,
) -> Vec<String> {
    decode_metadata_asset(heap, interner, bytes, default_env)
        .map(|value| string_elements(heap, interner, value))
        .unwrap_or_default()
}

pub(super) fn named_list_parts(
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
