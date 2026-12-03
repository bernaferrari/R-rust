use r_runtime::embed::PureSession;

fn fixture_files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("DESCRIPTION", include_bytes!("fixtures/gnu-lazyload-tiny/DESCRIPTION")),
        ("NAMESPACE", include_bytes!("fixtures/gnu-lazyload-tiny/NAMESPACE")),
        ("R/tinygnu.rdx", include_bytes!("fixtures/gnu-lazyload-tiny/R/tinygnu.rdx")),
        ("R/tinygnu.rdb", include_bytes!("fixtures/gnu-lazyload-tiny/R/tinygnu.rdb")),
        ("R/sysdata.rdx", include_bytes!("fixtures/gnu-lazyload-tiny/R/sysdata.rdx")),
        ("R/sysdata.rdb", include_bytes!("fixtures/gnu-lazyload-tiny/R/sysdata.rdb")),
        ("data/Rdata.rdx", include_bytes!("fixtures/gnu-lazyload-tiny/data/Rdata.rdx")),
        ("data/Rdata.rdb", include_bytes!("fixtures/gnu-lazyload-tiny/data/Rdata.rdb")),
    ]
}

fn unique_root(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "rport-{label}-{}-{}",
        std::process::id(),
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ))
}

fn write_host_fixture(root: &std::path::Path) -> std::path::PathBuf {
    let package = root.join("library").join("tinygnu");
    for directory in [package.join("R"), package.join("data")] {
        std::fs::create_dir_all(directory).expect("fixture directory");
    }
    for (name, bytes) in fixture_files() {
        std::fs::write(package.join(name), bytes).expect("fixture file");
    }
    root.join("library")
}

fn validation_script(library: &str) -> String {
    format!(
        r#"
.libPaths("{library}")
library(tinygnu)
stopifnot(make_pair(2) == 42)
stopifnot(identical(pair_data$values, c(1, 2, 3)), identical(pair_data$label, "tiny"))
stopifnot(identical(get_peer_marker(1), "two"), identical(get_peer_marker(2), "one"))
stopifnot(identical(tinygnu:::e1$peer$peer, tinygnu:::e1))
stopifnot(identical(environment(make_pair), asNamespace("tinygnu")))
stopifnot(environmentIsLocked(asNamespace("tinygnu")))
stopifnot(secret_sum() == 3)
stopifnot(exists("public_data"), identical(public_data, c(10L, 20L, 30L)))
data(public_data, package = "tinygnu")
stopifnot(identical(public_data, c(10L, 20L, 30L)))
cat("gnu-lazyload-ok")
"#
    )
}

#[test]
fn gnu_installed_package_lazyloads_code_sysdata_data_and_cyclic_environments() {
    let root = unique_root("gnu-lazyload");
    let library = write_host_fixture(&root);
    let mut session = PureSession::new();
    let output = session
        .eval_output(&validation_script(&library.to_string_lossy()))
        .expect("GNU lazyload validation");
    assert!(output.ends_with("gnu-lazyload-ok"), "{output}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gnu_lazyload_records_stay_on_disk_until_first_force() {
    let root = unique_root("gnu-lazyload-force");
    let library = write_host_fixture(&root);
    let package = library.join("tinygnu");
    let mut session = PureSession::new();
    session
        .eval_output(&format!(
            ".libPaths(\"{}\")\nlibrary(tinygnu)",
            library.to_string_lossy()
        ))
        .expect("package attaches without forcing function records");
    std::fs::remove_file(package.join("R").join("tinygnu.rdb")).expect("remove code database");
    let error = session
        .eval_output("make_pair(2)")
        .expect_err("first force must need the on-disk record");
    assert!(
        error.contains("lazy-load database") || error.contains("corrupt"),
        "unexpected error: {error}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gnu_lazyload_reads_every_database_byte_through_browser_vfile() {
    let mut session = PureSession::new();
    session.enable_browser_files();
    for (name, bytes) in fixture_files() {
        session.import_file(&format!("/lib/tinygnu/{name}"), bytes);
    }
    let output = session
        .eval_output(&validation_script("/lib"))
        .expect("browser GNU lazyload validation");
    assert!(output.ends_with("gnu-lazyload-ok"), "{output}");
}
