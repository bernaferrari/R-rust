#![forbid(unsafe_code)]

use r_base::session::Session;

fn session() -> Result<Session, r_base::session::BootstrapError> {
    let mut s = Session::try_new()?;
    r_core::vfile::enable_browser_files(&mut s.heap);
    for (file, text) in [
        (
            "demoLib/DESCRIPTION",
            "Package: demoLib\nTitle: A Test Package\nVersion: 1.0\n",
        ),
        ("demoLib/NAMESPACE", "export(publicName, protectedName)\n"),
        (
            "demoLib/R/names.R",
            "publicName <- function() 42L\nprotectedName <- function() 43L\n",
        ),
        (
            "childLib/DESCRIPTION",
            "Package: childLib\nTitle: Child Package\nVersion: 1.0\nDepends: demoLib\n",
        ),
        ("childLib/NAMESPACE", "export(childName)\n"),
        ("childLib/R/name.R", "childName <- function() 44L\n"),
    ] {
        let imported = r_core::vfile::import_browser_file(
            &mut s.heap,
            &format!("library/{file}"),
            text.as_bytes().to_vec(),
        );
        assert!(imported.is_ok(), "import {file} failed: {imported:?}");
    }
    let res = s.eval_script(".libPaths('/library')");
    assert!(res.is_ok(), "set libPaths failed: {res:?}");
    Ok(s)
}

#[test]
fn library_index_and_help_do_not_load_packages() {
    session()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- library(lib.loc = "/library")
        stopifnot(inherits(x, "libraryIQR"),
                  identical(names(x), c("header", "results", "footer")),
                  identical(colnames(x$results), c("Package", "LibPath", "Title")),
                  identical(x$results[, 1], c("childLib", "demoLib")),
                  identical(x$results[, 3], c("Child Package", "A Test Package")),
                  length(format(x)) == 3L)
        y <- library(help = demoLib, lib.loc = "/library")
        stopifnot(inherits(y, "packageInfo"), y$name == "demoLib", length(y$info) == 3L,
                  any(grepl("A Test Package", y$info[[1L]])), !isNamespaceLoaded("demoLib"))
        stopifnot(!library(absent, logical.return = TRUE, quietly = TRUE))
    "#,
        )
        .unwrap();
}

#[test]
fn selection_only_limits_the_search_path_copy() {
    session().expect("initialize session").eval_script(r#"
        error <- tryCatch(library(demoLib, include.only = "absent"), error = conditionMessage)
        stopifnot(grepl("not found in namespace", error), !("package:demoLib" %in% search()))
        pkg <- "demoLib"
        ok <- withVisible(library(pkg, character.only = TRUE, logical.return = TRUE,
                                  include.only = "publicName"))
        stopifnot(ok$value, ok$visible, identical(ls("package:demoLib"), "publicName"),
                  demoLib::protectedName() == 43L, environmentIsLocked(as.environment("package:demoLib")))
        library(childLib, exclude = "childName")
        stopifnot(!length(ls("package:childLib")), childLib::childName() == 44L)
    "#).unwrap();
}

#[test]
fn include_only_defaults_to_skipping_dependencies() {
    session()
        .expect("initialize session")
        .eval_script(
            r#"
        stopifnot(require(childLib, quietly = TRUE, include.only = "childName"),
                  !("package:demoLib" %in% search()), childName() == 44L)
    "#,
        )
        .unwrap();
}

#[test]
fn conflict_policy_rolls_back_and_startup_messages_are_suppressible() {
    session()
        .expect("initialize session")
        .eval_script(
            r#"
        publicName <- function() -1L
        options(conflicts.policy = "strict")
        err <- tryCatch(library(demoLib), error = identity)
        stopifnot(inherits(err, "packageConflictError"), err$package == "demoLib",
                  !("package:demoLib" %in% search()))
        withCallingHandlers(suppressPackageStartupMessages({
            library(demoLib, mask.ok = "publicName", warn.conflicts = TRUE)
            packageStartupMessage("hidden")
        }), packageStartupMessage = function(m) stop("message leaked"))
        stopifnot(publicName() == -1L, demoLib::publicName() == 42L)
    "#,
        )
        .unwrap();
}

#[test]
fn library_paths_normalize_existing_directories_and_merge_site_and_system() {
    session()
        .expect("initialize session")
        .eval_script(
            r#"
        result <- withVisible(.libPaths(c("missing", "/library", "/library/.",
                                         "/library/demoLib/DESCRIPTION")))
        stopifnot(!result$visible, identical(result$value, .libPaths()),
                  identical(.libPaths(), c("/library", .Library)))
        .libPaths("/library/[dc]*Lib")
        stopifnot(identical(.libPaths(), c("/library/childLib", "/library/demoLib", .Library)))
        .libPaths(character())
        stopifnot(identical(.libPaths(), .Library))
        local({
            paths <- .libPaths
            env <- new.env(parent = environment(paths))
            env$.Library.site <- "/library/demoLib"
            env$.lib.loc <- .libPaths()
            environment(paths) <- env
            stopifnot(identical(paths("/library"), c("/library", env$.Library.site, .Library)),
                      identical(paths("/library", include.site = FALSE), c("/library", .Library)))
        })
    "#,
        )
        .unwrap();
}

#[test]
fn virtual_library_can_be_selected_before_its_first_package_upload() {
    let mut s = session().expect("initialize session");
    s.eval_script(r#".libPaths("incoming"); stopifnot(identical(.libPaths(), .Library))"#)
        .unwrap();
    r_core::vfile::import_browser_file(
        &mut s.heap,
        "incoming/latePkg/DESCRIPTION",
        b"Package: latePkg\nVersion: 1.0\n".to_vec(),
    )
    .unwrap();
    s.eval_script(
        r#"
        saved <- .libPaths()
        .libPaths(character())
        .libPaths(saved)
        stopifnot(identical(find.package("latePkg"), "incoming/latePkg"),
                  identical(.libPaths()[1L], "incoming"))
        .libPaths(character())
        stopifnot(identical(.libPaths(), .Library))
    "#,
    )
    .unwrap();
}

#[test]
fn implicit_s4_generics_respect_conflict_policy_on_attach_and_reattach() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
        withCallingHandlers(library(stats4), packageStartupMessage=function(m) stop("unexpected generic conflict"))
        detach("package:stats4")
        options(conflicts.policy="strict")
        err <- tryCatch(library(stats4), error=identity)
        stopifnot(inherits(err,"packageConflictError"), !("package:stats4" %in% search()))
        options(conflicts.policy=list(generics.ok=FALSE))
        reported <- FALSE
        withCallingHandlers(library(stats4), packageStartupMessage=function(m) {
            if (grepl("AIC",conditionMessage(m))) reported <<- TRUE
            invokeRestart("muffleMessage")
        })
        stopifnot(reported)
        detach("package:stats4")
        options(conflicts.policy=list(error=TRUE, generics.ok=TRUE))
        withCallingHandlers(library(stats4), packageStartupMessage=function(m) stop("unexpected generic conflict"))
        detach("package:stats4")
        options(conflicts.policy="depends.ok")
        withCallingHandlers(library(stats4), packageStartupMessage=function(m) stop("unexpected generic conflict"))
        detach("package:methods", force=TRUE)
        options(conflicts.policy=NULL)
        withCallingHandlers(library(methods), packageStartupMessage=function(m) stop("unexpected generic conflict"))
    "#,
        )
        .unwrap();
}
