use super::RecordInventory;
use r_core::gnuser;
use r_core::heap::LazyReferenceKey;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

pub(super) fn vector_elements(heap: &r_core::heap::Heap, value: ValueId) -> Vec<ValueId> {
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
pub(super) fn decode_database_index(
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
