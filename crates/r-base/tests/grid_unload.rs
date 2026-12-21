#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn grid_unload_releases_devices_and_rebuilds_a_fresh_namespace() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
options(warn=1, useFancyQuotes=FALSE)
event <- packageEvent("grid","onUnload")
calls <- character()
setHook(event,function(pkg,path) {
    invisible(gc())
    stopifnot(isNamespaceLoaded(pkg),!("package:grid" %in% search()))
    calls <<- c(calls,pkg)
})
observe <- function(ns) {
    messages <- character()
    result <- withCallingHandlers(unloadNamespace(ns),warning=function(w) {
        messages <<- c(messages,conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    stopifnot(is.null(result), !isNamespaceLoaded("grid"), !("grid" %in% loadedNamespaces()))
    messages
}
stopifnot(identical(observe("grid"), character()))
first <- loadNamespace("grid")
stopifnot(unname(getNamespaceName(first)) == "grid",
          identical(observe(first),character()),
          identical(observe("grid"),character()))
invisible(library(grid))
stopifnot(!identical(first,asNamespace("grid")))
pdf(NULL)
pdf(NULL)
grid.newpage()
msg <- "shutting down all devices when unloading 'grid' namespace"
stopifnot(identical(observe("grid"), msg), dev.cur() == 1L,
          !("package:grid" %in% search()))
op <- options(device=function(...) {})
stopifnot(requireNamespace("grid",quietly=TRUE))
failure <- 'no active device and default getOption("device") is invalid'
stopifnot(identical(tryCatch(grid::grid.newpage(),error=conditionMessage),failure),
          identical(observe("grid"), msg), identical(unname(calls),rep("grid",3L)))
options(op)
setHook(event,NULL,"replace")
stopifnot(identical(tryCatch(unloadNamespace("base"),error=conditionMessage),
                    "operation not allowed on base namespace"),
          isNamespaceLoaded("base"))
"#,
        )
        .unwrap();
}

#[test]
fn source_importers_prevent_unloading_their_grid_provider() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    for (path, contents) in [
        (
            "DESCRIPTION",
            "Package: usesgrid\nVersion: 1.0\nImports: grid\n",
        ),
        ("NAMESPACE", "importFrom(grid, unit)\nexport(size)\n"),
        ("R/size.R", "size <- function() unit(1, 'mm')\n"),
    ] {
        r_core::vfile::import_browser_file(
            &mut session.heap,
            &format!("installed/usesgrid/{path}"),
            contents.as_bytes().to_vec(),
        )
        .unwrap();
    }
    session
        .eval_script(
            r#"
.libPaths("/installed")
options(useFancyQuotes=FALSE)
invisible(loadNamespace("usesgrid"))
first <- asNamespace("grid")
msg <- tryCatch(unloadNamespace("grid"), error=conditionMessage)
stopifnot(identical(msg, "namespace 'grid' is imported by 'usesgrid' so cannot be unloaded"),
          identical(first, asNamespace("grid")), grid::is.unit(usesgrid::size()))
"#,
        )
        .unwrap();
}
