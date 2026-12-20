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

#[cfg(feature = "compact-packages")]
mod pack_packages;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));
    let wasm = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
    if wasm && env::var_os("CARGO_FEATURE_BROWSER_ANALYSIS_TOOLS").is_some() {
        pack_analysis_tools(&output_dir);
    }
    #[cfg(feature = "compact-packages")]
    {
        println!("cargo:rerun-if-changed=pack_packages.rs");
        println!("cargo:rerun-if-changed=src/packages/compact/layout.rs");
        pack_packages::build(
            &output_dir,
            wasm && cfg!(feature = "browser-analysis-tools"),
        );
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
        if package == "stats" {
            split_lazy_stats_source(&output_dir);
            if wasm {
                pack_source(&output_dir, "stats-eager.R");
            }
        }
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

/// Partition top-level braced `sym <- function(...) { ... }` definitions in
/// `stats.R` into a lazy byte-range index plus a compact `stats-eager.R`
/// containing the remaining non-braced and side-effect expressions. Every
/// indexed symbol whose final definition is a braced function literal stays
/// a lightweight lazy promise at bootstrap and parses only on first access.
fn split_lazy_stats_source(output_dir: &Path) {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write as _;

    let bytes = fs::read(output_dir.join("stats.R")).expect("read staged stats.R");
    let mut candidates: Vec<(String, usize, usize, usize)> = Vec::new();
    let mut eager_symbols: BTreeSet<String> = BTreeSet::new();
    let mut eager_spans: Vec<(usize, usize)> = Vec::new();

    let mut pos = 0usize;
    while pos < bytes.len() {
        let gap_start = pos;
        pos = skip_ws_and_comments(&bytes, pos);
        if pos >= bytes.len() {
            break;
        }
        let stmt_start = pos;
        let at_col_zero = stmt_start == 0 || bytes[stmt_start - 1] == b'\n';
        if at_col_zero
            && let Some((name, rhs_start, stmt_end)) = try_match_braced_fn_def(&bytes, stmt_start)
        {
            candidates.push((name, stmt_start, rhs_start, stmt_end));
            pos = stmt_end;
            continue;
        }
        if at_col_zero && let Some(name) = try_match_lhs_symbol(&bytes, stmt_start) {
            eager_symbols.insert(name);
        }
        let stmt_end = scan_to_stmt_end(&bytes, stmt_start);
        eager_spans.push((gap_start, stmt_end));
        pos = stmt_end;
    }

    // Any symbol that also appears in an eager definition stays entirely eager
    // so sequential shadowing order never diverges from full stats.R evaluation.
    let mut lazy_map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (name, stmt_start, rhs_start, stmt_end) in candidates {
        if eager_symbols.contains(&name) {
            eager_spans.push((stmt_start, stmt_end));
        } else {
            lazy_map.insert(name, (rhs_start, stmt_end));
        }
    }
    eager_spans.sort_by_key(|&(start, _)| start);

    let mut eager = Vec::new();
    for (start, end) in eager_spans {
        eager.extend_from_slice(&bytes[start..end]);
        if !eager.ends_with(b"\n") {
            eager.push(b'\n');
        }
    }
    fs::write(output_dir.join("stats-eager.R"), &eager).expect("write stats-eager.R");

    let mut table =
        String::from("pub(crate) const STATS_LAZY_BINDINGS: &[(&str, usize, usize)] = &[\n");
    for (name, (start, end)) in &lazy_map {
        writeln!(table, "    ({name:?}, {start}, {end}),").unwrap();
    }
    table.push_str("];\n");
    fs::write(output_dir.join("stats_lazy_index.rs"), table).expect("write stats_lazy_index.rs");
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'.'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.' || b == b'_'
}

fn is_r_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "else"
            | "repeat"
            | "while"
            | "function"
            | "for"
            | "in"
            | "next"
            | "break"
            | "TRUE"
            | "FALSE"
            | "NULL"
            | "Inf"
            | "NaN"
            | "NA"
            | "NA_integer_"
            | "NA_real_"
            | "NA_complex_"
            | "NA_character_"
    )
}

fn skip_horiz_ws(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    pos
}

fn skip_ws_and_comments(bytes: &[u8], mut pos: usize) -> usize {
    loop {
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n' | b';') {
            pos += 1;
        }
        if pos < bytes.len() && bytes[pos] == b'#' {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        return pos;
    }
}

fn parse_symbol_token(bytes: &[u8], pos: usize) -> Option<(String, usize)> {
    if pos >= bytes.len() {
        return None;
    }
    if bytes[pos] == b'`' {
        let mut cur = pos + 1;
        let mut name = String::new();
        while cur < bytes.len() {
            if bytes[cur] == b'\\' && cur + 1 < bytes.len() {
                name.push(bytes[cur + 1] as char);
                cur += 2;
                continue;
            }
            if bytes[cur] == b'`' {
                if name.is_empty() {
                    return None;
                }
                return Some((name, cur + 1));
            }
            name.push(bytes[cur] as char);
            cur += 1;
        }
        return None;
    }
    if !is_ident_start(bytes[pos]) {
        return None;
    }
    // `.123` is a numeric literal, not an identifier.
    if bytes[pos] == b'.' && pos + 1 < bytes.len() && bytes[pos + 1].is_ascii_digit() {
        return None;
    }
    let mut cur = pos + 1;
    while cur < bytes.len() && is_ident_continue(bytes[cur]) {
        cur += 1;
    }
    let text = std::str::from_utf8(&bytes[pos..cur]).ok()?;
    if is_r_keyword(text) {
        return None;
    }
    Some((text.to_owned(), cur))
}

fn try_match_lhs_symbol(bytes: &[u8], pos: usize) -> Option<String> {
    let (name, after_sym) = parse_symbol_token(bytes, pos)?;
    let after_ws = skip_horiz_ws(bytes, after_sym);
    if bytes[after_ws..].starts_with(b"<-")
        || (bytes[after_ws..].starts_with(b"=") && !bytes[after_ws..].starts_with(b"=="))
    {
        Some(name)
    } else {
        None
    }
}

fn skip_quoted(bytes: &[u8], pos: usize, quote: u8) -> Option<usize> {
    let mut cur = pos + 1;
    while cur < bytes.len() {
        if bytes[cur] == b'\\' {
            cur += 2;
            continue;
        }
        if bytes[cur] == quote {
            return Some(cur + 1);
        }
        cur += 1;
    }
    None
}

fn try_skip_raw_string(bytes: &[u8], pos: usize) -> Option<usize> {
    if pos + 2 >= bytes.len() || !matches!(bytes[pos], b'r' | b'R') {
        return None;
    }
    let quote = bytes[pos + 1];
    if !matches!(quote, b'"' | b'\'') {
        return None;
    }
    let mut cur = pos + 2;
    let dash_start = cur;
    while cur < bytes.len() && bytes[cur] == b'-' {
        cur += 1;
    }
    let dashes = cur - dash_start;
    if cur >= bytes.len() {
        return None;
    }
    let close_delim = match bytes[cur] {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        _ => return None,
    };
    cur += 1;
    while cur < bytes.len() {
        if bytes[cur] == close_delim
            && cur + 1 + dashes < bytes.len()
            && bytes[cur + 1..cur + 1 + dashes].iter().all(|&b| b == b'-')
            && bytes[cur + 1 + dashes] == quote
        {
            return Some(cur + 2 + dashes);
        }
        cur += 1;
    }
    None
}

fn skip_balanced(bytes: &[u8], pos: usize, open: u8, close: u8) -> Option<usize> {
    if pos >= bytes.len() || bytes[pos] != open {
        return None;
    }
    let mut depth = 1usize;
    let mut cur = pos + 1;
    while cur < bytes.len() && depth > 0 {
        match bytes[cur] {
            b'#' => {
                while cur < bytes.len() && bytes[cur] != b'\n' {
                    cur += 1;
                }
            }
            b'"' | b'\'' | b'`' => {
                cur = skip_quoted(bytes, cur, bytes[cur])?;
            }
            b'r' | b'R'
                if (cur == 0 || !is_ident_continue(bytes[cur - 1]))
                    && cur + 2 < bytes.len()
                    && matches!(bytes[cur + 1], b'"' | b'\'') =>
            {
                if let Some(next) = try_skip_raw_string(bytes, cur) {
                    cur = next;
                } else {
                    cur += 1;
                }
            }
            b if b == open => {
                depth += 1;
                cur += 1;
            }
            b if b == close => {
                depth -= 1;
                cur += 1;
            }
            _ => cur += 1,
        }
    }
    if depth == 0 { Some(cur) } else { None }
}

fn try_match_braced_fn_def(bytes: &[u8], pos: usize) -> Option<(String, usize, usize)> {
    let (name, after_sym) = parse_symbol_token(bytes, pos)?;
    let after_ws = skip_horiz_ws(bytes, after_sym);
    let after_op = if bytes[after_ws..].starts_with(b"<-") {
        after_ws + 2
    } else if bytes[after_ws..].starts_with(b"=") && !bytes[after_ws..].starts_with(b"==") {
        after_ws + 1
    } else {
        return None;
    };
    let rhs_start = skip_ws_and_comments(bytes, after_op);
    if !bytes[rhs_start..].starts_with(b"function") {
        return None;
    }
    let after_kw = rhs_start + b"function".len();
    if after_kw < bytes.len() && is_ident_continue(bytes[after_kw]) {
        return None;
    }
    let lparen = skip_ws_and_comments(bytes, after_kw);
    let after_params = skip_balanced(bytes, lparen, b'(', b')')?;
    let lbrace = skip_ws_and_comments(bytes, after_params);
    let after_body = skip_balanced(bytes, lbrace, b'{', b'}')?;
    let after_trail = skip_horiz_ws(bytes, after_body);
    if after_trail < bytes.len() && !matches!(bytes[after_trail], b'\n' | b'\r' | b'#' | b';') {
        return None;
    }
    Some((name, rhs_start, after_body))
}

fn scan_to_stmt_end(bytes: &[u8], mut cur: usize) -> usize {
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut brace = 0usize;
    while cur < bytes.len() {
        match bytes[cur] {
            b'#' => {
                while cur < bytes.len() && bytes[cur] != b'\n' {
                    cur += 1;
                }
            }
            b'"' | b'\'' | b'`' => {
                if let Some(next) = skip_quoted(bytes, cur, bytes[cur]) {
                    cur = next;
                } else {
                    return bytes.len();
                }
            }
            b'r' | b'R'
                if (cur == 0 || !is_ident_continue(bytes[cur - 1]))
                    && cur + 2 < bytes.len()
                    && matches!(bytes[cur + 1], b'"' | b'\'') =>
            {
                if let Some(next) = try_skip_raw_string(bytes, cur) {
                    cur = next;
                } else {
                    cur += 1;
                }
            }
            b'(' => {
                paren += 1;
                cur += 1;
            }
            b')' => {
                paren = paren.saturating_sub(1);
                cur += 1;
            }
            b'[' => {
                bracket += 1;
                cur += 1;
            }
            b']' => {
                bracket = bracket.saturating_sub(1);
                cur += 1;
            }
            b'{' => {
                brace += 1;
                cur += 1;
            }
            b'}' => {
                brace = brace.saturating_sub(1);
                cur += 1;
            }
            b'\n' if paren == 0 && bracket == 0 && brace == 0 => {
                return cur + 1;
            }
            _ => cur += 1,
        }
    }
    bytes.len()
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
