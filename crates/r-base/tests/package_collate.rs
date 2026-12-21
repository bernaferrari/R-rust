#![forbid(unsafe_code)]
use r_base::session::Session;

fn fixture(collate: &str) -> Result<Session, r_base::session::BootstrapError> {
    let mut session = Session::try_new()?;
    r_core::vfile::enable_browser_files(&mut session.heap);
    let description = format!("Package: collated\nVersion: 1.0\n{collate}\n");
    for (name, text) in [
        ("DESCRIPTION", description.as_str()),
        ("NAMESPACE", "export(value)\n"),
        ("R/a.R", "value <- seed + 2L\n"),
        ("R/z.R", "seed <- 40L\n"),
    ] {
        let imported = r_core::vfile::import_browser_file(
            &mut session.heap,
            &format!("library/collated/{name}"),
            text.as_bytes().to_vec(),
        );
        assert!(imported.is_ok(), "import {name} failed: {imported:?}");
    }
    let res = session.eval_script(".libPaths('/library')");
    assert!(res.is_ok(), "set libPaths failed: {res:?}");
    Ok(session)
}

#[test]
fn source_package_honors_quoted_continuation_and_platform_collation() {
    let platform = if cfg!(windows) { "windows" } else { "unix" };
    for fields in [
        "Collate: 'z.R'\n   \"a.R\"".to_string(),
        format!("Collate: a.R z.R\nCollate.{platform}: z.R a.R"),
    ] {
        fixture(&fields)
            .expect("initialize session")
            .eval_script("library(collated); stopifnot(identical(value,42L))")
            .unwrap();
    }
}

#[test]
fn invalid_collation_is_rejected_before_namespace_registration() {
    for (spec, message) in [
        ("z.R a.R z.R", "duplicated files in 'Collate' field"),
        (
            "z.R a.R ../other.R",
            "files in 'Collate' field missing from",
        ),
        ("z.R", "missing from 'Collate' field"),
    ] {
        fixture(&format!("Collate: {spec}"))
            .expect("initialize session")
            .eval_script(&format!(
                r#"
err <- tryCatch(loadNamespace("collated"), error=conditionMessage)
stopifnot(grepl("{message}", err, fixed=TRUE), !isNamespaceLoaded("collated"))
"#
            ))
            .unwrap();
    }
}
