use r_runtime::embed::PureSession;

const INVALID_BYTECODE_RDB: &[u8] = include_bytes!("fixtures/gnu-lazyload-tiny/R/tinygnu-bc43.rdb");

fn fixture_files() -> Vec<(&'static str, &'static [u8])> {
    vec![
        (
            "tinygnu/DESCRIPTION",
            include_bytes!("fixtures/gnu-lazyload-tiny/DESCRIPTION"),
        ),
        (
            "tinygnu/NAMESPACE",
            include_bytes!("fixtures/gnu-lazyload-tiny/NAMESPACE"),
        ),
        (
            "tinygnu/R/tinygnu.rdx",
            include_bytes!("fixtures/gnu-lazyload-tiny/R/tinygnu.rdx"),
        ),
        (
            "tinygnu/R/tinygnu.rdb",
            include_bytes!("fixtures/gnu-lazyload-tiny/R/tinygnu.rdb"),
        ),
        (
            "tinygnu/R/sysdata.rdx",
            include_bytes!("fixtures/gnu-lazyload-tiny/R/sysdata.rdx"),
        ),
        (
            "tinygnu/R/sysdata.rdb",
            include_bytes!("fixtures/gnu-lazyload-tiny/R/sysdata.rdb"),
        ),
        (
            "tinygnu/data/Rdata.rdx",
            include_bytes!("fixtures/gnu-lazyload-tiny/data/Rdata.rdx"),
        ),
        (
            "tinygnu/data/Rdata.rdb",
            include_bytes!("fixtures/gnu-lazyload-tiny/data/Rdata.rdb"),
        ),
        (
            "tinydep/DESCRIPTION",
            include_bytes!("fixtures/gnu-lazyload-tiny/tinydep/DESCRIPTION"),
        ),
        (
            "tinydep/NAMESPACE",
            include_bytes!("fixtures/gnu-lazyload-tiny/tinydep/NAMESPACE"),
        ),
        (
            "tinydep/R/tinydep.rdx",
            include_bytes!("fixtures/gnu-lazyload-tiny/tinydep/R/tinydep.rdx"),
        ),
        (
            "tinydep/R/tinydep.rdb",
            include_bytes!("fixtures/gnu-lazyload-tiny/tinydep/R/tinydep.rdb"),
        ),
    ]
}

fn unique_root(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "rport-{label}-{}-{}",
        std::process::id(),
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ))
}

fn write_host_fixture(root: &std::path::Path) -> std::path::PathBuf {
    let library = root.join("library");
    for (name, bytes) in fixture_files() {
        let path = library.join(name);
        if let Some(parent) = path.parent() {
            assert!(std::fs::create_dir_all(parent).is_ok(), "fixture directory");
        }
        assert!(std::fs::write(&path, bytes).is_ok(), "fixture file");
    }
    library
}

fn validation_script(library: &str) -> String {
    format!(
        r#"
.libPaths("{library}")
library(tinygnu)
gctorture(TRUE)
stopifnot(make_pair(2) == 42)
stopifnot(tinygnu:::delayed_value == 42)
stopifnot(identical(pair_data$values, c(1, 2, 3)), identical(pair_data$label, "tiny"))
stopifnot(identical(get_peer_marker(1), "two"), identical(get_peer_marker(2), "one"))
stopifnot(identical(tinygnu:::e1$peer$peer, tinygnu:::e1))
stopifnot(identical(environment(make_pair), asNamespace("tinygnu")))
stopifnot(environmentIsLocked(asNamespace("tinygnu")))
srcref <- attr(make_pair, "srcref")
stopifnot(identical(class(srcref), "srcref"), is.environment(attr(srcref, "srcfile")))
stopifnot(secret_sum() == 3)
stopifnot(exists("public_data"), identical(public_data, c(10L, 20L, 30L)))
data(public_data, package = "tinygnu")
stopifnot(identical(public_data, c(10L, 20L, 30L)))
library(tinydep)
stopifnot(double_pair(2) == 84)
gctorture(FALSE)
cat("gnu-lazyload-ok")
"#
    )
}

#[test]
fn gnu_installed_package_lazyloads_code_sysdata_data_and_cyclic_environments() {
    let root = unique_root("gnu-lazyload");
    let library = write_host_fixture(&root);
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(&validation_script(&library.to_string_lossy()))
        .expect("GNU lazyload validation");
    assert!(output.ends_with("gnu-lazyload-ok"), "{output}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gnu_lazyload_unevaluated_namespace_promise_survives_workspace_round_trip() {
    let root = unique_root("gnu-lazyload-workspace");
    let library = write_host_fixture(&root);
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(&format!(
            r#"
.libPaths("{}")
library(tinygnu)
# Preserve unevaluated promises, even when the package uses a private fetch primitive.
ns <- asNamespace("tinygnu")
call <- substitute(make_pair, ns)
stopifnot(is.call(call))
out <- rawConnection(raw(), "wb")
save(list = "make_pair", envir = ns, eval.promises = FALSE, file = out)
input <- rawConnection(rawConnectionValue(out), "rb")
close(out)
restored <- new.env(parent = emptyenv())
stopifnot(identical(load(input, envir = restored), "make_pair"))
close(input)
stopifnot(restored$make_pair(2) == 42, identical(eval(unserialize(serialize(call, NULL))), make_pair))
for (name in c("internal_secret", "public_data")) {{
    src <- if (name == "internal_secret") ns else getNamespaceInfo("tinygnu", "lazydata")
    out <- rawConnection(raw(), "wb")
    save(list = name, envir = src, eval.promises = FALSE, file = out)
    input <- rawConnection(rawConnectionValue(out), "rb")
    close(out)
    stopifnot(identical(load(input, envir = restored), name))
    close(input)
    stopifnot(identical(restored[[name]], src[[name]]))
}}
cat("workspace-ok")
"#,
            library.to_string_lossy()
        ))
        .expect("GNU workspace retains the original namespace promise");
    assert!(output.ends_with("workspace-ok"), "{output}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gnu_lazyload_records_stay_on_disk_until_first_force() {
    let root = unique_root("gnu-lazyload-force");
    let library = write_host_fixture(&root);
    let package = library.join("tinygnu");
    let mut session = PureSession::try_new().expect("initialize session");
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
fn gnu_lazyload_rejects_incompatible_bytecode_with_database_location() {
    let root = unique_root("gnu-lazyload-bc-version");
    let library = write_host_fixture(&root);
    let database = library.join("tinygnu").join("R").join("tinygnu.rdb");
    std::fs::write(&database, INVALID_BYTECODE_RDB).expect("install incompatible-bytecode fixture");
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .eval_output(&format!(
            ".libPaths(\"{}\")\nlibrary(tinygnu)",
            library.to_string_lossy()
        ))
        .expect("attach must stay lazy despite the incompatible function record");
    let error = session
        .eval_output("make_pair(2)")
        .expect_err("incompatible bytecode must not silently execute");
    assert!(error.contains("tinygnu.rdb"), "{error}");
    assert!(error.contains("offset 5340 length 260"), "{error}");
    assert!(error.contains("bytecode version 43"), "{error}");
    assert!(error.contains("9..12"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn gnu_lazyload_reads_every_database_byte_through_browser_vfile() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    for (name, bytes) in fixture_files() {
        session.import_file(&format!("/lib/{name}"), bytes);
    }
    let output = session
        .eval_output(&validation_script("/lib"))
        .expect("browser GNU lazyload validation");
    assert!(output.ends_with("gnu-lazyload-ok"), "{output}");
}

#[test]
fn public_lazyload_filters_shares_environments_and_defers_browser_fetch() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    // Installing promises and running a filtered callback need only the index.
    for (name, bytes) in fixture_files() {
        if !name.ends_with(".rdb") {
            session.import_file(&format!("/lib/{name}"), bytes);
        }
    }
    session
        .eval_output(
            r#"
        msg <- tryCatch(suppressWarnings(lazyLoad("/lib/missing", new.env())),
                        error=conditionMessage)
        stopifnot(identical(msg, "cannot open the connection"))
        db <- "/lib/tinygnu/R/tinygnu"
        e <- new.env(parent=emptyenv())
        lazyLoad(db, e, function(n) n %in% c("pair_data", "e1", "e2"))
        stopifnot(identical(ls(e), c("e1", "e2", "pair_data")))
        selected <- lazyLoadDBexec(db, function(d) {
            stopifnot(is.environment(d), is.function(d$envhook),
                      identical(d$datafile,paste0(db,".rdb")),
                      identical(d$vals$e1,c(1281L,51L)))
            d$vars
        }, function(n) n=="e1")
        stopifnot(identical(selected,"e1"))
        "#,
        )
        .unwrap();
    for (name, bytes) in fixture_files() {
        if name.ends_with(".rdb") {
            session.import_file(&format!("/lib/{name}"), bytes);
        }
    }
    session
        .eval_output(
            r#"
        gctorture(TRUE)
        stopifnot(identical(e$e1$peer,e$e2), identical(e$e2$peer,e$e1),
                  identical(e$e2$marker,"two"), identical(e$pair_data$values,c(1,2,3)))
        local({
            lazyLoad(db, filter=function(n) n=="pair_data")
            stopifnot(identical(pair_data$label, "tiny"))
        })
        .libPaths("/lib")
        library(tinygnu)
        x <- new.env()
        lazyLoad(db, x)
        stopifnot(x$make_pair(2)==42, x$delayed_value==42,
                  identical(environment(x$make_pair),asNamespace("tinygnu")))
        src <- attr(attr(x$make_pair, "srcref"), "srcfile")
        stopifnot(is.environment(src), is.character(src$original$lines))
        gctorture(FALSE)
        "#,
        )
        .unwrap();
}
