#![cfg(not(target_arch = "wasm32"))]

use r_core::env;
use r_core::heap::IoState;
use r_core::id::ValueId;
use std::path::{Path, PathBuf};
use std::process::Command;

fn oracle_path(
    prefix: Option<PathBuf>,
    default: Option<PathBuf>,
    required: bool,
) -> Result<Option<PathBuf>, String> {
    // Match install_r_oracle.sh: an empty prefix selects the default cache.
    let prefix = prefix.filter(|p| !p.as_os_str().is_empty());
    let optional = !required && prefix.is_none();
    let Some(prefix) = prefix.or(default) else {
        return if optional {
            Ok(None)
        } else {
            Err("no home directory or RPORT_R_ORACLE_PREFIX for required GNU R".into())
        };
    };
    // Only a missing optional installation is skippable. A partial install,
    // a broken symlink or an inaccessible directory must fail the probe.
    if optional
        && matches!(prefix.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(None);
    }
    let path = prefix
        .join("bin")
        .join(format!("Rscript{}", std::env::consts::EXE_SUFFIX));
    let metadata = path
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    Ok(Some(path))
}

fn locate_oracle() -> Result<Option<PathBuf>, String> {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../oracle/r-oracle.json"))
            .map_err(|e| format!("invalid oracle/r-oracle.json: {e}"))?;
    let commit = manifest["source"]["commit"]
        .as_str()
        .ok_or("missing source commit in oracle/r-oracle.json")?;
    let Some(path) = oracle_path(
        std::env::var_os("RPORT_R_ORACLE_PREFIX").map(PathBuf::from),
        std::env::home_dir().map(|home| home.join(".cache/rport/r-oracle").join(commit)),
        std::env::var_os("RPORT_REQUIRE_PINNED_ORACLE").is_some_and(|v| v == "1"),
    )?
    else {
        return Ok(None);
    };
    let validation = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/validate_r_oracle.py"
        ))
        .arg("--runtime")
        .arg(&path)
        .output()
        .map_err(|e| format!("run GNU oracle validator: {e}"))?;
    if !validation.status.success() {
        return Err(format!(
            "GNU oracle validation failed: {}",
            String::from_utf8_lossy(&validation.stderr)
        ));
    }
    Ok(Some(path))
}

fn oracle_rscript() -> Option<&'static Path> {
    static ORACLE: std::sync::OnceLock<Result<Option<PathBuf>, String>> =
        std::sync::OnceLock::new();
    ORACLE
        .get_or_init(locate_oracle)
        .as_ref()
        .expect("locate pinned GNU Rscript")
        .as_deref()
}

#[test]
fn only_a_missing_optional_oracle_can_be_skipped() {
    let temp = IoState::default();
    let root = temp.session_temp_path().expect("temporary oracle cache");
    let missing = root.join("missing");
    assert_eq!(oracle_path(None, Some(missing.clone()), false), Ok(None));
    assert!(oracle_path(None, Some(missing.clone()), true).is_err());
    assert!(oracle_path(Some(missing), None, false).is_err());
    assert!(oracle_path(None, Some(root.to_owned()), false).is_err());

    let bin = root.join("bin");
    std::fs::create_dir(&bin).expect("create oracle bin directory");
    let path = bin.join(format!("Rscript{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&path, []).expect("write placeholder for path discovery");
    assert_eq!(
        oracle_path(Some(PathBuf::new()), Some(root.to_owned()), false),
        Ok(Some(path))
    );
}

fn global_binding(session: &mut r_base::session::Session, name: &str) -> ValueId {
    let sym = session.interner.intern_symbol(name);
    env::lookup_in_frame(&session.heap, session.global_env, sym)
        .unwrap_or_else(|| panic!("missing global binding '{name}'"))
        .value
}

type WriterFixture = (r_base::session::Session, Vec<(String, ValueId)>);

fn writer_fixture() -> Result<WriterFixture, r_base::session::BootstrapError> {
    let mut session = r_base::session::Session::try_new()?;
    let res = session.eval_script(
        r#"
shared_env <- new.env(parent=globalenv())
shared_env$mul <- 21L
make_pair <- function(x) x * mul
environment(make_pair) <- shared_env
cycle_a <- new.env(parent=emptyenv())
cycle_b <- new.env(parent=emptyenv())
cycle_a$peer <- cycle_b
cycle_b$peer <- cycle_a
attr_carrier <- structure(1, meta=shared_env)
answer <- 42L
delayedAssign("later", 40 + 2)
parsed <- parse(text="a <- 1\na", keep.source=TRUE)
"#,
    );
    assert!(res.is_ok(), "writer fixture evaluates: {res:?}");
    let names = [
        "answer",
        "make_pair",
        "shared_env",
        "cycle_a",
        "attr_carrier",
        "later",
        "parsed",
    ];
    let mut variables = Vec::new();
    for name in names {
        let value = global_binding(&mut session, name);
        variables.push((name.to_string(), value));
    }
    Ok((session, variables))
}

fn run_oracle(oracle: &Path, script: &str, path: &Path, marker: &str) -> std::io::Result<()> {
    let output = Command::new(oracle)
        .args(["--vanilla", "-e", script])
        .arg(path)
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.ends_with(marker),
        "GNU oracle status {}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    Ok(())
}

#[test]
fn gnu_r_loads_and_forces_rports_lazyload_database() {
    let Some(oracle) = oracle_rscript() else {
        eprintln!("pinned GNU oracle is unavailable; skipping cross-implementation validation");
        return;
    };
    let (mut session, variables) = writer_fixture().expect("initialize session");
    let temp = IoState::default();
    let root = temp
        .session_temp_path()
        .expect("oracle temporary directory");
    for compressed in 0..=3 {
        let archive = r_base::lazyload::write_database(
            &mut session.heap,
            &mut session.interner,
            &variables,
            compressed,
        )
        .expect("write lazy database");
        let filebase = root.join(format!("probe{compressed}"));
        std::fs::write(filebase.with_extension("rdb"), &archive.rdb).expect("write rdb");
        std::fs::write(filebase.with_extension("rdx"), &archive.rdx).expect("write rdx");
    }
    let filebase = root.join("probe");

    let script = r#"
for (kind in 0:3) {
filebase <- paste0(commandArgs(trailingOnly=TRUE)[[1L]], kind)
e <- new.env(parent=emptyenv())
lazyLoad(filebase, e)
stopifnot(identical(e$answer, 42L))
stopifnot(identical(e$make_pair(2), 42))
stopifnot(identical(environment(e$make_pair), e$shared_env))
stopifnot(identical(e$shared_env$mul, 21L))
stopifnot(identical(e$cycle_a$peer$peer, e$cycle_a))
stopifnot(identical(attr(e$attr_carrier, "meta"), e$shared_env))
stopifnot(identical(e$later, 42))
sf <- attr(e$parsed, "srcfile")
stopifnot(is.environment(sf))
stopifnot(identical(class(sf), c("srcfilecopy", "srcfile")))
stopifnot(identical(sf$lines, c("a <- 1", "a")))
}
cat("gnu-r-writer-oracle-ok")
"#;
    run_oracle(oracle, script, &filebase, "gnu-r-writer-oracle-ok")
        .expect("spawn pinned GNU Rscript");
}

#[test]
fn gnu_r_loads_rports_lazyload_database_with_bytecode_closure() {
    let mut heap = r_core::heap::Heap::new();
    let mut interner = r_core::intern::SymbolInterner::new();
    let (compiled, consumed) = r_core::gnuser::decode_rds(
        &mut heap,
        &mut interner,
        include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds"),
        ValueId::GLOBAL_ENV,
        &|_| None,
    )
    .expect("GNU compiled-closure fixture decodes");
    assert_eq!(
        consumed,
        include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds").len()
    );
    assert!(
        heap.compiled_body(compiled).is_some(),
        "fixture must begin as a compiled closure"
    );
    let variables = vec![("compiled".to_string(), compiled)];
    let archive = r_base::lazyload::write_database(&mut heap, &mut interner, &variables, 0)
        .expect("write bytecode database");
    let (offset, length) = archive.variables[0].1;
    let plaintext = &archive.rdb[offset as usize..(offset + length) as usize];
    let mut readback_heap = r_core::heap::Heap::new();
    let mut readback_interner = r_core::intern::SymbolInterner::new();
    let (readback, _) = r_core::gnuser::decode_rds(
        &mut readback_heap,
        &mut readback_interner,
        plaintext,
        ValueId::GLOBAL_ENV,
        &|_| None,
    )
    .expect("written bytecode record decodes");
    assert!(
        readback_heap.compiled_body(readback).is_some(),
        "written record must carry BCODESXP rather than degrading to source"
    );

    let Some(oracle) = oracle_rscript() else {
        eprintln!("pinned GNU oracle is unavailable; skipping bytecode writer validation");
        return;
    };
    let temp = IoState::default();
    let root = temp
        .session_temp_path()
        .expect("oracle temporary directory");
    let filebase = root.join("probe");
    std::fs::write(filebase.with_extension("rdb"), &archive.rdb).expect("write rdb");
    std::fs::write(filebase.with_extension("rdx"), &archive.rdx).expect("write rdx");
    let script = r#"
e <- new.env(parent=emptyenv())
lazyLoad(commandArgs(trailingOnly=TRUE)[[1L]], e)
stopifnot(identical(e$compiled(2L), 2L))
cat("gnu-r-writer-bytecode-ok")
"#;
    run_oracle(oracle, script, &filebase, "gnu-r-writer-bytecode-ok")
        .expect("spawn pinned GNU Rscript");
}

fn namespace_writer_fixture() -> Result<WriterFixture, r_base::session::BootstrapError> {
    let mut session = r_base::session::Session::try_new()?;
    let res = session.eval_script(
        r#"
tinyns <- new.env(parent=globalenv())
make_pair <- function(x) x * mul
environment(make_pair) <- tinyns
mul <- 21L
answer <- 42L
"#,
    );
    assert!(res.is_ok(), "namespace fixture evaluates: {res:?}");
    let namespace = global_binding(&mut session, "tinyns");
    session
        .heap
        .packages
        .package_registry
        .insert("tinywrite".to_string(), namespace);
    let mut variables = Vec::new();
    for name in ["answer", "make_pair", "mul"] {
        let value = global_binding(&mut session, name);
        variables.push((name.to_string(), value));
    }
    Ok((session, variables))
}

#[test]
fn gnu_r_package_loader_resolves_rports_namespace_references() {
    let Some(oracle) = oracle_rscript() else {
        eprintln!("pinned GNU oracle is unavailable; skipping package-loader validation");
        return;
    };
    let temp = IoState::default();
    let root = temp
        .session_temp_path()
        .expect("oracle temporary directory");
    let source = root.join("source").join("tinywrite");
    let library = root.join("library");
    std::fs::create_dir_all(source.join("R")).expect("source R directory");
    std::fs::create_dir_all(&library).expect("install library directory");
    std::fs::write(
        source.join("DESCRIPTION"),
        concat!(
            "Package: tinywrite\n",
            "Type: Package\n",
            "Title: Tiny Writer Package\n",
            "Version: 0.1.0\n",
            "Author: R-port tests\n",
            "Maintainer: R-port tests <nobody@example.com>\n",
            "Description: Tiny package used to validate rport lazyload writer output.\n",
            "License: MIT\n",
            "Encoding: UTF-8\n"
        ),
    )
    .expect("source DESCRIPTION");
    std::fs::write(source.join("NAMESPACE"), "export(make_pair)\n").expect("source NAMESPACE");
    std::fs::write(
        source.join("R").join("code.R"),
        "make_pair <- function(x) x\n",
    )
    .expect("source R code");

    let oracle_r = oracle.with_file_name(format!("R{}", std::env::consts::EXE_SUFFIX));
    let install = Command::new(&oracle_r)
        .arg("CMD")
        .arg("INSTALL")
        .arg(format!("--library={}", library.display()))
        .arg(&source)
        .output()
        .expect("spawn pinned GNU R CMD INSTALL");
    assert!(
        install.status.success(),
        "GNU R CMD INSTALL failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&install.stdout),
        String::from_utf8_lossy(&install.stderr)
    );

    let (mut session, variables) = namespace_writer_fixture().expect("initialize session");
    let archive =
        r_base::lazyload::write_database(&mut session.heap, &mut session.interner, &variables, 1)
            .expect("write namespace lazy database");
    let installed_r = library.join("tinywrite").join("R");
    std::fs::write(installed_r.join("tinywrite.rdb"), &archive.rdb).expect("replace rdb");
    std::fs::write(installed_r.join("tinywrite.rdx"), &archive.rdx).expect("replace rdx");

    let script = r#"
.libPaths(commandArgs(trailingOnly=TRUE)[[1L]])
library(tinywrite)
stopifnot(identical(make_pair(2), 42))
stopifnot(identical(environment(make_pair), asNamespace("tinywrite")))
stopifnot(identical(get("mul", asNamespace("tinywrite")), 21L))
stopifnot(identical(get("answer", asNamespace("tinywrite")), 42L))
cat("gnu-r-writer-package-ok")
"#;
    run_oracle(oracle, script, &library, "gnu-r-writer-package-ok")
        .expect("spawn pinned GNU Rscript");
}
