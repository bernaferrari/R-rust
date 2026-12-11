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
fn concatenate_package(fragment_dir: &Path, output_dir: &Path, package: &str, output_name: &str) {
    // Directory watching catches a newly added fragment that is not yet in
    // the manifest; the per-file entries below catch ordinary content edits.
    println!("cargo:rerun-if-changed={}", fragment_dir.display());
    let manifest_path = fragment_dir.join("manifest.txt");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    let manifest = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", manifest_path.display()));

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
    for entry in fs::read_dir(fragment_dir)
        .unwrap_or_else(|error| panic!("failed to list {}: {error}", fragment_dir.display()))
    {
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

/// Keep the raw sources available to native builds and the public source
/// inventory. Browser bootstrap reads one packed source at a time.
fn pack_source(output: &Path, name: &str) {
    use std::io::Write;
    let bytes = fs::read(output.join(name)).expect("read R source");
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&bytes).expect("compress R source");
    fs::write(
        output.join(format!("{name}.z")),
        encoder.finish().expect("finish R source"),
    )
    .expect("write compressed R source");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));
    let wasm = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if wasm && env::var_os("CARGO_FEATURE_BROWSER_ANALYSIS_TOOLS").is_some() {
        pack_analysis_tools(&output_dir);
    }
    let rlevel = Path::new("src/assets/rlevel");
    for (package, output_name) in [
        ("base", "base.R"),
        ("stats", "stats.R"),
        ("utils", "utils-fragments.R"),
        ("grDevices", "grDevices.R"),
        ("methods", "methods.R"),
    ] {
        concatenate_package(&rlevel.join(package), &output_dir, package, output_name);
        if wasm {
            pack_source(&output_dir, output_name);
        }
    }
    for name in ["utils.R", "compiler.R", "tools.R"] {
        let file = rlevel.join(name);
        println!("cargo:rerun-if-changed={}", file.display());
        fs::copy(&file, output_dir.join(name)).expect("stage R source");
        if wasm {
            pack_source(&output_dir, name);
        }
    }
}

// The native generator checks each retained record. Recheck the source and
// packed hashes here so the overlay cannot silently drift from its database.
fn pack_analysis_tools(output: &Path) {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let dir = Path::new("src/assets/packages/tools");
    println!("cargo:rerun-if-changed={}", dir.display());
    let overlay = dir.join("browser-analysis");
    let source = fs::read(dir.join("tools.rdb")).expect("tools database");
    let manifest = fs::read_to_string(overlay.join("ranges.txt")).expect("tools overlay ranges");
    let mut lines = manifest.lines();
    let expected = lines.next().expect("tools overlay digest");
    let mut cursor = 0;
    let mut packed = Vec::new();
    for line in lines {
        let (start, end) = line.split_once(' ').expect("tools record range");
        let start: usize = start.parse().expect("record offset");
        let end: usize = end.parse().expect("record end");
        assert!(
            cursor <= start && start < end && end <= source.len(),
            "invalid tools record range"
        );
        packed.extend_from_slice(&source[cursor..start]);
        cursor = end;
    }
    packed.extend_from_slice(&source[cursor..]);
    packed.extend_from_slice(&fs::read(overlay.join("refusal.rdb")).expect("tools refusal record"));
    let digest = Sha256::new()
        .chain_update(fs::read(dir.join("index.rds")).expect("tools index"))
        .chain_update(&source)
        .chain_update(fs::read(overlay.join("index.rds")).expect("tools overlay index"))
        .chain_update(&packed)
        .finalize();
    let mut actual = String::new();
    for byte in digest {
        write!(actual, "{byte:02x}").unwrap();
    }
    assert_eq!(
        actual, expected,
        "stale tools overlay; regenerate with the pack_browser_analysis_tools example"
    );
    fs::write(output.join("tools-analysis.rdb"), packed).expect("write tools overlay");
}
