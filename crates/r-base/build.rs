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

#[path = "src/assets/datasets/records.rs"]
mod datasets;

/// Inflate one lazy record: u32 big-endian uncompressed length, the 'Z'
/// lzma2 marker, then the raw lzma2 stream. Plain '0' records pass through
/// exactly as the canonical container's expansion fallback arranges.
fn inflate_dataset_record(slice: &[u8]) -> Option<Vec<u8>> {
    let prefix = slice.get(..4)?;
    let expected = u32::from_be_bytes(prefix.try_into().ok()?) as usize;
    let marker = *slice.get(4)?;
    let data = slice.get(5..)?;
    if marker == b'0' {
        return Some(data.get(..expected)?.to_vec());
    }
    if marker != b'Z' {
        return None;
    }
    // The dictionary derives from the expected output length exactly as
    // the canonical reader sizes it — no valid match refers farther back
    // than the complete output.
    let dictionary = expected
        .checked_next_power_of_two()
        .unwrap_or(usize::MAX)
        .clamp(4096, 8 * 1024 * 1024) as u32;
    let mut decoder = lzma_rust2::Lzma2Stream::new(dictionary);
    let mut out: Vec<u8> = Vec::with_capacity(expected);
    let mut chunk = [0u8; 8192];
    let mut input = data;
    loop {
        let result = decoder
            .process(input, &mut chunk, lzma_rust2::Action::Finish)
            .ok()?;
        out.extend_from_slice(&chunk[..result.bytes_produced]);
        if out.len() > expected {
            return None;
        }
        input = &input[result.bytes_consumed..];
        if result.status == lzma_rust2::Status::StreamEnd {
            return if out.len() == expected {
                Some(out)
            } else {
                None
            };
        }
        if result.bytes_consumed == 0 && result.bytes_produced == 0 {
            return None;
        }
    }
}

fn expand_dataset_frames(output_dir: &Path) {
    println!("cargo:rerun-if-changed=src/assets/datasets/records.rs");
    println!("cargo:rerun-if-changed=src/assets/datasets/Rdata.rdb");

    let mut output = Vec::new();
    let mut bounds = Vec::new();
    for &(name, offset, size) in datasets::OBJECTS {
        let offset = offset as usize;
        let end = offset.checked_add(size as usize).expect("dataset range");
        let record = datasets::DATABASE
            .get(offset..end)
            .unwrap_or_else(|| panic!("invalid range for dataset {name}"));
        let frame = inflate_dataset_record(record)
            .filter(|bytes| bytes.starts_with(b"RBG1"))
            .unwrap_or_else(|| panic!("invalid compressed frame for dataset {name}"));

        let start = output.len();
        output.extend_from_slice(&frame);
        bounds.extend_from_slice(&(start as u64).to_le_bytes());
        bounds.extend_from_slice(&(output.len() as u64).to_le_bytes());
    }
    fs::write(output_dir.join("dataset-frames.rbg"), output).expect("write dataset frames");
    fs::write(output_dir.join("dataset-frame-bounds.bin"), bounds).expect("write dataset ranges");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && env::var_os("CARGO_FEATURE_BROWSER_ANALYSIS_TOOLS").is_some()
    {
        pack_analysis_tools(&output_dir);
    }
    expand_dataset_frames(&output_dir);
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
