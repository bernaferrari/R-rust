use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

use super::container::{
    asset_for_package, inflate_package_record, logical_true, string_elements, vector_elements,
};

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
        slot.flags.set_s4(true);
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

pub(super) fn lazy_variable_promise(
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
