use r_core::env;
use r_core::id::ValueId;

const ORACLE_RSCRIPT: &str = "/Users/bernardoferrari/.cache/rport/r-oracle/bac583951b728e97b9786804d3b4081f0fe18df5/bin/Rscript";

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

fn global_binding(session: &mut r_base::session::Session, name: &str) -> ValueId {
    let sym = session.interner.intern_symbol(name);
    env::lookup_in_frame(&session.heap, session.global_env, sym)
        .unwrap_or_else(|| panic!("missing global binding '{name}'"))
        .value
}

fn writer_fixture() -> (r_base::session::Session, Vec<(String, ValueId)>) {
    let mut session = r_base::session::Session::new();
    session
        .eval_script(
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
        )
        .expect("writer fixture evaluates");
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
    (session, variables)
}

fn r_string(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[test]
fn gnu_r_loads_and_forces_rports_lazyload_database() {
    if !std::path::Path::new(ORACLE_RSCRIPT).exists() {
        eprintln!("pinned GNU oracle is unavailable; skipping cross-implementation validation");
        return;
    }
    let (mut session, variables) = writer_fixture();
    let archive =
        r_base::lazyload::write_database(&mut session.heap, &mut session.interner, &variables, 1)
            .expect("write lazy database");
    let root = unique_root("gnu-lazyload-writer-oracle");
    std::fs::create_dir_all(&root).expect("oracle temporary directory");
    let filebase = root.join("probe");
    std::fs::write(filebase.with_extension("rdb"), &archive.rdb).expect("write rdb");
    std::fs::write(filebase.with_extension("rdx"), &archive.rdx).expect("write rdx");

    let script = format!(
        r#"
filebase <- "{}"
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
cat("gnu-r-writer-oracle-ok")
"#,
        r_string(&filebase)
    );
    let output = std::process::Command::new(ORACLE_RSCRIPT)
        .arg("--vanilla")
        .arg("-e")
        .arg(script)
        .output()
        .expect("spawn pinned GNU Rscript");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.ends_with("gnu-r-writer-oracle-ok"),
        "GNU oracle status {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    let _ = std::fs::remove_dir_all(&root);
}
