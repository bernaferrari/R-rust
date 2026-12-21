#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn base_helpers_and_deparse_match_pinned_gnu_r() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(include_str!("fixtures/browser-base.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/browser-base.out"));
}

#[test]
fn workspace_image_roundtrips_hidden_bindings_and_preserves_siblings() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    let output = session
        .eval_script(
            r#"
x <- 42L
.hidden <- "saved"
writeLines("existing", "stateTmp")
save.image("state")
x <- 0L
.hidden <- NULL
invisible(load("state"))
stopifnot(x == 42L, identical(.hidden,"saved"))
stopifnot(identical(readLines("stateTmp"),"existing"), !file.exists("stateTmp1"))
stopifnot(file.rename("state","./state"),file.exists("state"))
stopifnot(!file.rename("state","missing/state"),file.exists("state"))
cat("OK\n")
"#,
        )
        .unwrap();
    assert_eq!(output, "OK\n");
}

#[test]
fn alternate_library_loads_imports_and_attaches_depends() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    for (name, dependencies, namespace, code) in [
        (
            "ShipImport",
            "",
            "export(answer)",
            "answer <- function() 7L",
        ),
        ("ShipDep", "", "export(dep)", "dep <- function() 8L"),
        (
            "ShipTop",
            "Imports: ShipImport (>= 1.0)\nDepends: ShipDep",
            "importFrom(ShipImport, answer)\nexport(run)",
            "run <- function() answer()",
        ),
        (
            "ShipBroken",
            "Imports: ShipImport (>= 2.0)",
            "importFrom(ShipImport, answer)\nexport(run)",
            "run <- function() answer()",
        ),
    ] {
        let description = format!("Package: {name}\nVersion: 1.0\n{dependencies}\n");
        for (path, content) in [
            ("DESCRIPTION", description.as_str()),
            ("NAMESPACE", namespace),
            ("R/f.R", code),
        ] {
            r_core::vfile::import_browser_file(
                &mut session.heap,
                &format!("alternate/{name}/{path}"),
                content.as_bytes().to_vec(),
            )
            .unwrap();
        }
    }
    let output = session
        .eval_script(include_str!("fixtures/alternate-library.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/alternate-library.out"));
    session
        .eval_script(
            r#"
        stopifnot(!requireNamespace("ShipBroken", lib.loc="alternate", quietly=TRUE))
        stopifnot(!isNamespaceLoaded("ShipBroken"), run() == 7L)
    "#,
        )
        .unwrap();
}

#[test]
fn clustering_summaries_and_call_modes_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(include_str!("fixtures/clustering.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/clustering.out"));
}

#[test]
fn reshape_validates_extents_and_drops_only_the_expected_labels() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(include_str!("fixtures/dimensions.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/dimensions.out"));
}

#[test]
fn require_namespace_reports_only_the_first_load_and_returns_invisibly() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
seen <- character()
check <- function() withCallingHandlers(
    withVisible(requireNamespace("splines")),
    packageStartupMessage = function(m) {
        seen <<- c(seen, conditionMessage(m))
        invokeRestart("muffleMessage")
    })
stopifnot(identical(check(), list(value=TRUE, visible=FALSE)),
          identical(check(), list(value=TRUE, visible=FALSE)),
          identical(seen, "Loading required namespace: splines\n"),
          identical(withVisible(requireNamespace("AbsentPkg", quietly=TRUE)),
                    list(value=FALSE, visible=FALSE)))
options(useFancyQuotes=FALSE)
msg <- tryCatch(loadNamespace("AbsentPkg"), error=conditionMessage)
stopifnot(identical(msg, "there is no package called 'AbsentPkg'"))
"#,
        )
        .unwrap();
}
