use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

use super::container::{
    PACKAGE_ASSETS, PackageAsset, decode_index_inventory, decode_metadata_asset, logical_true,
    named_list_parts, string_elements,
};
use super::lazy::{
    builtin_package_path, lazy_variable_promise, load_package_variable, name_environment,
    name_package_attachment,
};
use super::s3::populate_s3_methods;
use crate::session::{BootstrapError, define_startup_binding};

/// Populate one namespace's exports environment with GNU's character
/// indirection bindings. Conversion stores the resolved export target vector
/// in exports.rds; aliases that differ from their target are a later
/// metadata refinement, but the overwhelmingly common identity indirection
/// is exactly GNU's object shape.
fn populate_exports_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    asset: &PackageAsset,
) -> Result<(), BootstrapError> {
    let package = asset.name;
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
        return Err(asset.invalid("namespace exports environment"));
    };
    let exports = decode_metadata_asset(heap, interner, asset.exports, namespace)
        .ok_or_else(|| asset.invalid("exports.rds"))?;
    let Some(RObject::String(names)) = heap.object(exports) else {
        return Err(asset.invalid("exports.rds"));
    };
    if r_core::attrib::get_attrib(heap, interner, exports, "dim").is_some() {
        return Err(asset.invalid("exports.rds"));
    }
    for name in names.clone() {
        let target = interner.string_text(name).to_owned();
        if target.is_empty() || target == "\0NA" {
            return Err(asset.invalid("exports.rds"));
        }
        let indirection = heap.alloc(RObject::String(vec![name]));
        define_startup_binding(heap, interner, exports_env, package, &target, indirection)?;
    }
    Ok(())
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

/// Seal the namespace environments exactly as GNU does once loading finishes:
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

/// Remove package-owned primitive backing bindings from the flat base frame
/// after every namespace, fragment, wrapper, S3 table, and attachment copy
/// has been initialized. The object identities remain live in their owning
/// namespaces and in the primitive registry; only the incorrect baseenv
/// ownership disappears, matching GNU's package environment hierarchy.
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

/// Install the namespace's eager metadata and lazy variable bindings in
/// the registered frames. All reference placeholders must already exist.
fn install_namespace_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    loader: ValueId,
    asset: &PackageAsset,
) -> Result<(), BootstrapError> {
    let runtime = heap
        .packages
        .namespace_runtime
        .get(asset.name)
        .ok_or_else(|| asset.invalid("namespace"))?;
    let namespace = runtime
        .namespace_env
        .ok_or_else(|| asset.invalid("namespace"))?;
    let variable_names: Vec<_> = runtime.variables.keys().cloned().collect();
    // The metadata environment key is package-specific — stats uses
    // env::1 while methods uses another persistent reference — so decode
    // the .__NAMESPACE__. variable itself rather than guessing a key.
    let metadata = load_package_variable(heap, interner, asset.name, ".__NAMESPACE__.")
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .ok_or_else(|| asset.invalid(".__NAMESPACE__."))?;
    let package = heap.alloc(RObject::String(vec![interner.intern_string(asset.name)]));
    for name in variable_names {
        let value = if name == ".__NAMESPACE__." {
            metadata
        } else {
            lazy_variable_promise(heap, interner, loader, package, &name, namespace)
        };
        define_startup_binding(heap, interner, namespace, asset.name, &name, value)?;
    }
    let path = builtin_package_path(heap, interner, asset.name);
    define_startup_binding(heap, interner, metadata, asset.name, "path", path)?;
    // These frames are persistent references. A fresh substitute would
    // disconnect namespace metadata from the bindings installed below.
    let mut metadata_frame = |name: &str| {
        env::lookup_in_frame(heap, metadata, interner.intern_symbol(name))
            .map(|binding| binding.value)
            .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
            .ok_or_else(|| asset.invalid(name))
    };
    let exports = metadata_frame("exports")?;
    let lazydata = metadata_frame("lazydata")?;
    let table = load_package_variable(heap, interner, asset.name, ".__S3MethodsTable__.")
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .ok_or_else(|| asset.invalid(".__S3MethodsTable__."))?;
    define_startup_binding(
        heap,
        interner,
        namespace,
        asset.name,
        ".__S3MethodsTable__.",
        table,
    )?;
    let runtime = heap
        .packages
        .namespace_runtime
        .get_mut(asset.name)
        .ok_or_else(|| asset.invalid("namespace"))?;
    runtime.exports_env = Some(exports);
    runtime.lazydata_env = Some(lazydata);
    runtime.s3methods_env = Some(table);
    Ok(())
}

/// Initialize every baked package namespace from its lazy database. This
/// preserves the existing registry surface while replacing hollow export
/// shells with GNU's namespace object chain: namespace → imports → base,
/// metadata/reference environments, lazy variable promises, exports
/// indirection, S3 tables, and a separate attachable exports-copy
/// environment.
pub fn initialize_baked_package_namespaces(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) -> Result<(), BootstrapError> {
    initialize_namespaces(heap, interner, base, PACKAGE_ASSETS)
}

fn initialize_namespaces(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    assets: &[PackageAsset],
) -> Result<(), BootstrapError> {
    // Pass 1: create namespace and imports frames and decode inventories.
    // Registration precedes decoding so T_NAMESPACE references resolve even
    // when one package's graph mentions another package.
    for asset in assets {
        let imports = env::new_environment(heap, base);
        name_environment(heap, interner, imports, &format!("imports:{}", asset.name));
        let namespace = env::new_environment(heap, imports);
        heap.register_loaded_namespace(asset.name, namespace);
        let (variables, references, _compressed) =
            decode_index_inventory(heap, interner, asset.index, namespace)
                .ok_or_else(|| asset.invalid("index.rds"))?;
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
    let reference_keys: Vec<(String, Vec<String>)> = assets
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
    for asset in assets {
        install_namespace_bindings(heap, interner, loader, asset)?;
    }

    // Pass 4: metadata environments and registration side environments.
    // Every namespace promise exists before import copying, so provider
    // bindings can be copied without forcing them.
    // Export indirections must exist in every dependency before any
    // consumer resolves imports. GNU loads providers before dependent
    // namespaces; with the baked dependency-closure already registered,
    // the two-pass arrangement preserves that dependency order without
    // forcing lazy bindings.
    for asset in assets {
        populate_exports_environment(heap, interner, asset)?;
    }
    for asset in assets {
        populate_imports_environment(heap, interner, asset.name);
    }
    for asset in assets {
        populate_s3_methods(heap, interner, asset, base)?;
        build_attached_package_environment(heap, interner, asset.name, base)
            .ok_or_else(|| asset.invalid("attachment"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_package_metadata_stops_installation_and_identifies_the_asset() {
        let original = crate::packages::asset_for_package("graphics").unwrap();
        for (resource, bytes) in [
            ("index.rds", b"damaged".as_slice()),
            ("exports.rds", b"damaged"),
            ("exports.rds", original.index),
            ("exports.rds", original.s3methods),
            ("S3methods.rds", b"damaged"),
            ("S3methods.rds", original.exports),
        ] {
            let mut asset = PackageAsset { ..*original };
            match resource {
                "index.rds" => asset.index = bytes,
                "exports.rds" => asset.exports = bytes,
                "S3methods.rds" => asset.s3methods = bytes,
                _ => unreachable!(),
            }
            let mut heap = Heap::new();
            let mut interner = SymbolInterner::new();
            let base = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
            let error =
                initialize_namespaces(&mut heap, &mut interner, base, &[asset]).unwrap_err();
            assert!(
                error.to_string().contains(&format!("graphics/{resource}")),
                "{error}"
            );
        }
    }
}
