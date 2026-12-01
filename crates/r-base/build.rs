use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Concatenate the evaluation-order-sensitive base R fragments exactly as
/// the manifest pins them. The fragments are pure byte cuts of the former
/// monolithic base.R: no separator, normalization, sorting, or reordering is
/// permitted here because later R definitions can shadow earlier ones. When
/// bootstrap dependencies interleave pieces of one GNU source unit, the
/// largest contiguous piece keeps the unit's exact file name and the other
/// pieces carry `.partNN` suffixes in original encounter order.
fn concatenate_package(
    fragment_dir: &Path,
    output_dir: &Path,
    package: &str,
    output_name: &str,
) {
    // Directory watching catches a newly added fragment that is not yet in
    // the manifest; the per-file entries below catch ordinary content edits.
    println!("cargo:rerun-if-changed={}", fragment_dir.display());
    let manifest_path = fragment_dir.join("manifest.txt");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    let manifest = fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
        panic!("failed to read {}: {error}", manifest_path.display())
    });

    let mut concatenated = Vec::new();
    let mut listed_files = BTreeSet::new();
    for (index, line) in manifest.lines().enumerate() {
        let line_number = index + 1;
        let file_name = line;
        assert!(
            !file_name.is_empty() && file_name.trim() == file_name,
            "{}:{line_number}: manifest entries must be non-empty exact file names",
            manifest_path.display()
        );
        assert!(
            file_name.ends_with(".R")
                && !file_name.contains('/')
                && !file_name.contains('\\')
                && file_name != "manifest.txt",
            "{}:{line_number}: invalid {package} fragment file name {file_name:?}",
            manifest_path.display()
        );
        assert!(
            listed_files.insert(file_name.to_owned()),
            "{}:{line_number}: duplicate manifest entry {file_name:?}",
            manifest_path.display()
        );

        let path = fragment_dir.join(file_name);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path)
            .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
        concatenated.extend_from_slice(&bytes);
    }
    assert!(
        !concatenated.is_empty(),
        "{} does not list any {package} R fragments",
        manifest_path.display()
    );

    // Every fragment in the directory must be in the manifest. This catches an
    // accidentally orphaned edit that would otherwise silently change future
    // manual concatenations but not the compiled bootstrap source.
    let mut disk_files = BTreeSet::new();
    for entry in fs::read_dir(fragment_dir).unwrap_or_else(|error| {
        panic!("failed to list {}: {error}", fragment_dir.display())
    }) {
        let entry = entry.unwrap_or_else(|error| {
            panic!("failed to read a {package} fragment directory entry: {error}")
        });
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "R") {
            let file_name = entry.file_name();
            let file_name = file_name.to_str().unwrap_or_else(|| {
                panic!(
                    "non-UTF-8 {package} fragment file name in {}",
                    fragment_dir.display()
                )
            });
            disk_files.insert(file_name.to_owned());
        }
    }
    let unlisted: Vec<_> = disk_files.difference(&listed_files).collect();
    assert!(
        unlisted.is_empty(),
        "{package} R fragments missing from {}: {unlisted:?}",
        manifest_path.display()
    );

    let output = output_dir.join(output_name);
    fs::write(&output, concatenated)
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", output.display()));
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));
    let rlevel = Path::new("src/assets/rlevel");
    for (package, output_name) in [
        ("base", "base.R"),
        ("stats", "stats.R"),
        ("utils", "utils-fragments.R"),
        ("grDevices", "grDevices.R"),
        ("methods", "methods.R"),
    ] {
        concatenate_package(&rlevel.join(package), &output_dir, package, output_name);
    }
}
