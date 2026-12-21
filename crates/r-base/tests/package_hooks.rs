#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn hooks_observe_namespace_and_search_path_with_retry_after_failure() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    for (path, contents) in [
        (
            "DESCRIPTION",
            r#"Package: hooktrial
Title: Check Session Hook Ordering
Version: 0.1.0
Author: Test Author
Maintainer: Test Author <example@example.org>
Description: Source package used to verify namespace load and attachment hooks.
License: GPL-2
"#,
        ),
        (
            "NAMESPACE",
            r#"export(pub_name)
"#,
        ),
        (
            "R/hooks.R",
            r#"pub_name <- function() "ok"
record <- function(kind,lib,pkg) {
    invisible(gc())
    stopifnot(identical(Sys.getenv("_R_NS_LOAD_"), pkg))
    options(hook.events=c(getOption("hook.events"), paste(kind,pkg,basename(lib),
        isNamespaceLoaded(pkg), paste0("package:",pkg) %in% search())))
    if (identical(kind,getOption("hook.fail"))) stop("refused")
}
.onLoad <- function(libname,pkgname) record("load",libname,pkgname)
.onAttach <- function(libname,pkgname) record("attach",libname,pkgname)
"#,
        ),
    ] {
        r_core::vfile::import_browser_file(
            &mut session.heap,
            &format!("installed/hooktrial/{path}"),
            contents.as_bytes().to_vec(),
        )
        .unwrap();
    }
    let transcript = session
        .eval_script(
            r#"
.libPaths("/installed")
options(hook.events=NULL,hook.fail="load")
print(inherits(try(loadNamespace("hooktrial"),silent=TRUE),"try-error"))
stopifnot(identical(Sys.getenv("_R_NS_LOAD_", "clear"), "clear"))
print(isNamespaceLoaded("hooktrial"))
options(hook.fail="attach")
invisible(loadNamespace("hooktrial"))
print(inherits(try(library(hooktrial),silent=TRUE),"try-error"))
stopifnot(identical(Sys.getenv("_R_NS_LOAD_", "clear"), "clear"))
print(isNamespaceLoaded("hooktrial"))
print("package:hooktrial" %in% search())
options(hook.fail=NULL)
library(hooktrial)
library(hooktrial)
stopifnot(identical(Sys.getenv("_R_NS_LOAD_", "clear"), "clear"))
print(pub_name())
print(getOption("hook.events"))
"#,
        )
        .unwrap();
    assert_eq!(
        transcript,
        "[1] TRUE\n[1] FALSE\n[1] TRUE\n[1] TRUE\n[1] FALSE\n[1] \"ok\"\n[1] \"load hooktrial installed TRUE FALSE\" \n[2] \"load hooktrial installed TRUE FALSE\" \n[3] \"attach hooktrial installed TRUE TRUE\"\n[4] \"attach hooktrial installed TRUE TRUE\"\n"
    );
}

#[test]
fn s3_methods_are_available_in_hooks_and_survive_provider_retry() {
    for (script, expected) in [
        (
            r#".libPaths("/installed")
options(fail.provider=TRUE)
invisible(loadNamespace("hookclient"))
print(isNamespaceLoaded("hookgen"))
print(inherits(try(loadNamespace("hookgen"),silent=TRUE),"try-error"))
print(isNamespaceLoaded("hookgen"))
print(getOption("local.method"))
options(fail.provider=FALSE)
library(hookgen)
print(showcase(structure(1,class="widget")))
"#,
            r#"[1] FALSE
[1] TRUE
[1] FALSE
[1] "local"
[1] "foreign"
"#,
        ),
        (
            r#".libPaths("/installed")
options(load.provider=TRUE)
invisible(loadNamespace("hookclient"))
print(getOption("local.method"))
print(getOption("foreign.method"))
"#,
            r#"[1] "local"
[1] "foreign"
"#,
        ),
    ] {
        let mut session = Session::try_new().expect("initialize session");
        r_core::vfile::enable_browser_files(&mut session.heap);
        for (path, contents) in [
            (
                "hookgen/DESCRIPTION",
                r#"Package: hookgen
Version: 0.1.0
"#,
            ),
            (
                "hookgen/NAMESPACE",
                r#"export(showcase)
S3method(showcase,localClass,localImpl)
"#,
            ),
            (
                "hookgen/R/hooks.R",
                r#"showcase <- function(x) UseMethod("showcase")
localImpl <- function(x) "local"
.onLoad <- function(libname,pkgname) {
    invisible(gc())
    options(local.method=showcase(structure(1,class="localClass")))
    if (isTRUE(getOption("fail.provider"))) stop("refused")
}
.onAttach <- NULL
"#,
            ),
            (
                "hookclient/DESCRIPTION",
                r#"Package: hookclient
Version: 0.1.0
"#,
            ),
            (
                "hookclient/NAMESPACE",
                r#"S3method(hookgen::showcase,widget,describe)
"#,
            ),
            (
                "hookclient/R/hooks.R",
                r#"describe <- function(x) "foreign"
.onLoad <- function(libname,pkgname) {
    if (isTRUE(getOption("load.provider"))) {
        invisible(loadNamespace("hookgen"))
        options(foreign.method=hookgen::showcase(structure(1,class="widget")))
    }
}
"#,
            ),
        ] {
            r_core::vfile::import_browser_file(
                &mut session.heap,
                &format!("installed/{path}"),
                contents.as_bytes().to_vec(),
            )
            .unwrap();
        }
        assert_eq!(session.eval_script(script).unwrap(), expected);
    }
}

#[test]
fn source_can_resolve_its_namespace_and_failed_evaluation_rolls_back() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    for (path, contents) in [
        ("DESCRIPTION", "Package: selflookup\nVersion: 1.0\n"),
        ("NAMESPACE", "export(value)\n"),
        (
            "R/init.R",
            r#"ns <- asNamespace("selflookup")
stopifnot(identical(ns, environment()), isNamespaceLoaded("selflookup"))
assign("value", 42L, envir=ns)
options(source.observed = TRUE)
if (isTRUE(getOption("fail.source"))) stop("source refused")
"#,
        ),
    ] {
        r_core::vfile::import_browser_file(
            &mut session.heap,
            &format!("installed/selflookup/{path}"),
            contents.as_bytes().to_vec(),
        )
        .unwrap();
    }
    session
        .eval_script(
            r#"
.libPaths("/installed")
options(fail.source = TRUE)
msg <- tryCatch(loadNamespace("selflookup"), error=conditionMessage)
stopifnot(is.character(msg), isTRUE(getOption("source.observed")), !isNamespaceLoaded("selflookup"),
          !("selflookup" %in% loadedNamespaces()))
options(fail.source = FALSE)
ns <- loadNamespace("selflookup")
stopifnot(identical(ns, ns$ns), identical(selflookup::value, 42L),
          sum(loadedNamespaces() == "selflookup") == 1L)
"#,
        )
        .unwrap();
}
