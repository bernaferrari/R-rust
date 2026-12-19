use r_core::env;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

const LAZY_REFERENCE_PREFIX: &str = "env::";

#[derive(Default)]
pub(super) struct PersistentDiscovery {
    pub(super) keys: std::collections::HashMap<ValueId, String>,
    pub(super) ordered: Vec<ValueId>,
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

pub(super) fn environment_binding_entries(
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

pub(super) fn attribute_entries(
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

pub(super) fn split_lazy_binding_names(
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
pub(super) fn discover_persistent_environments(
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
