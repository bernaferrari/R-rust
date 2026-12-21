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
            .any(|entry| entry.binding == "C_pacf1" && entry.symbol == "pacf1" && entry.arity == 2)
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
    let record =
        inflate_package_record(asset.database, offset, size).expect("first stats record inflates");
    assert!(record.starts_with(b"RBG1"));
}

#[test]
fn stats_bindings_begin_lazy_and_metadata_is_persistent_identity() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let _global =
        crate::session::try_bootstrap_env(&mut heap, &mut interner).expect("bootstrap environment");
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

    // GNU's import hierarchy exactly: the base namespace is distinct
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
    let _global =
        crate::session::try_bootstrap_env(&mut heap, &mut interner).expect("bootstrap environment");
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
        #[cfg(feature = "compact-packages")]
        let original = {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/assets");
            let name = asset.name;
            let path = if name == "methods" {
                dir.join("methods/methods.rdb")
            } else {
                dir.join(format!("packages/{name}/{name}.rdb"))
            };
            std::fs::read(path).unwrap()
        };
        for (kind, inventory) in [("variable", &variables), ("reference", &references)] {
            for (name, (offset, size)) in inventory {
                #[cfg(feature = "compact-packages")]
                {
                    let frame = inflate_package_record(asset.database, *offset, *size).unwrap();
                    let expected = inflate_package_record(&original, *offset, *size).unwrap();
                    assert!(frame == expected, "{} {kind} {name}", asset.name);
                }
                #[cfg(not(feature = "compact-packages"))]
                {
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
