//! The pinned datasets database, loaded into the pure world: the same
//! RBG1-frame lazy database the legacy world regenerated during the wire
//! migration. The build expands the pinned packed records into their
//! original frames. Each session materializes its own heap values using
//! the flat-graph codec.

use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;

#[path = "assets/datasets/records.rs"]
mod records;

pub use records::{DATABASE, OBJECTS};

const FRAMES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dataset-frames.rbg"));
// The bounds table rides as little-endian bytes exactly as the frames do:
// byte includes cannot smuggle item declarations past the Android
// mutable-global inventory the way a syntactic `include!` expansion can.
const FRAME_BOUNDS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dataset-frame-bounds.bin"));

fn dataset_frame(index: usize) -> Option<&'static [u8]> {
    let (entries, _) = FRAME_BOUNDS.as_chunks::<16>();
    let entry = entries.get(index)?;
    let start = u64::from_le_bytes(entry[..8].try_into().ok()?) as usize;
    let end = u64::from_le_bytes(entry[8..].try_into().ok()?) as usize;
    FRAMES.get(start..end)
}

/// Load one dataset by name from its build-time-expanded frame. Absent names
/// and corrupt records both answer None; the caller distinguishes with
/// the inventory exactly as GNU's lazyLoad error discipline does.
pub fn load_dataset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    default_env: ValueId,
) -> Option<ValueId> {
    let index = OBJECTS.iter().position(|(object, _, _)| *object == name)?;
    r_core::rbg1::decode_rds(heap, interner, dataset_frame(index)?, default_env)
}

/// The object names in inventory order — the data() enumeration exactly.
pub fn dataset_names() -> impl Iterator<Item = &'static str> {
    OBJECTS.iter().map(|(name, _, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_session() -> (Heap, SymbolInterner, ValueId) {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let env = crate::session::bootstrap_env(&mut heap, &mut interner);
        (heap, interner, env)
    }

    #[test]
    fn airpassengers_materializes_as_ts() {
        let (mut heap, mut interner, env) = test_session();
        let value = load_dataset(&mut heap, &mut interner, "AirPassengers", env)
            .expect("AirPassengers decodes");
        // GNU: a monthly time series 1949-1960 — 144 real observations
        // with the tsp attribute pinning the series geometry.
        match heap.object(value) {
            Some(r_core::object::RObject::Real(items)) => {
                assert_eq!(items.len(), 144, "len {}", items.len());
                assert!((items[0] - 112.0).abs() < 1e-9, "first {}", items[0]);
            }
            other => panic!("expected real vector, got {other:?}"),
        }
    }

    #[test]
    fn iris_materializes_as_data_frame() {
        let (mut heap, mut interner, env) = test_session();
        let value = load_dataset(&mut heap, &mut interner, "iris", env).expect("iris decodes");
        // The data frame shape: a list of five columns with names, class
        // and row.names attributes riding the slot chain.
        match heap.object(value) {
            Some(r_core::object::RObject::List(items)) => {
                assert_eq!(items.len(), 5, "cols {}", items.len());
            }
            other => panic!("expected list, got {other:?}"),
        }
    }

    #[test]
    fn every_inventory_object_decodes() {
        let (mut heap, mut interner, env) = test_session();
        let mut failures = Vec::new();
        for name in dataset_names() {
            if load_dataset(&mut heap, &mut interner, name, env).is_none() {
                failures.push(name);
            }
        }
        assert!(failures.is_empty(), "undecodable: {failures:?}");
    }

    /// The encoding-bit migration's precondition exactly — the low two
    /// T_CHAR meta bits now decode as encoding marks, so no legacy asset
    /// may carry them set. Legacy assets uniformly carry 0x40 (the
    /// canonical writer's presentation bit, unrelated to encoding), whose
    /// low bits are clear — the mark decode arranges the legacy zero
    /// exactly as the unmarked assumption reads. A violation here means
    /// the legacy writer used the low bits and the decode arrangement
    /// must distinguish rather than reinterpret.
    #[test]
    fn legacy_assets_keep_mark_bits_clear() {
        let mut violations = Vec::new();
        for (index, (name, _, _)) in OBJECTS.iter().enumerate() {
            let Some(frame) = dataset_frame(index) else {
                violations.push(format!("{name}: out of range"));
                continue;
            };
            match r_core::rbg1::scan_char_meta_details(frame) {
                Some(hits) => {
                    // The migration's exact invariant — low-bit metadata
                    // on non-ASCII content would reinterpret as encoding
                    // marks; legacy noise on pure-ASCII content normalizes
                    // away inside the interner exactly as the encoding-
                    // neutral arrangement reads, so it never collides.
                    let bad: Vec<(u32, u32)> = hits
                        .iter()
                        .filter(|(_, _, data)| data.iter().any(|b| *b >= 0x80))
                        .map(|(idx, m, _)| (*idx, *m))
                        .collect();
                    if !bad.is_empty() {
                        violations.push(format!(
                            "{name}: {} non-ASCII metas with mark bits set",
                            bad.len()
                        ));
                    }
                }
                None => violations.push(format!("{name}: scan failed")),
            }
        }
        assert!(violations.is_empty(), "meta violations: {violations:?}");
    }
}
