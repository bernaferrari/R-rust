use r_runtime::embed::PureSession;

#[test]
fn namespace_queries_follow_lexical_boundaries_and_export_metadata() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session
        .eval_output(
            r#"
        ns <- asNamespace("stats")
        e <- new.env(parent = ns)
        child <- new.env(parent = e)
        stopifnot(identical(topenv(), globalenv()),
                  identical(topenv(child), ns),
                  identical(topenv(child, e), e),
                  identical(topenv(emptyenv()), globalenv()),
                  identical(topenv(baseenv()), baseenv()))
        e$.packageName <- "building"
        stopifnot(identical(topenv(child), e))
        exports <- getNamespaceExports("stats")
        stopifnot(length(exports) == 465L, identical(exports, getNamespaceExports(ns)),
                  "is.ts" %in% exports, ".S4methods" %in% getNamespaceExports("methods"))
        stopifnot(isNamespace(ns), !isNamespace(baseenv()), !isNamespace(e),
                  is.null(getNamespaceImports("base")),
                  identical(names(getNamespaceImports(ns)), c("base","graphics","grDevices","utils")))
        info <- new.env()
        info$spec <- "building"
        testns <- new.env(parent = emptyenv())
        testns$.__NAMESPACE__. <- info
        stopifnot(isNamespace(testns), identical(topenv(new.env(parent=testns)), testns))
        cat("passed")
    "#,
        )
        .unwrap();
    assert!(result.ends_with("passed"), "{result}");
}

#[test]
fn hist_dispatches_in_the_graphics_namespace_and_keeps_the_input_label() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session
        .eval_output(
            r#"
        stopifnot(identical(environment(graphics::hist), asNamespace("graphics")),
                  identical(get("hist", parent.env(asNamespace("stats"))), graphics::hist))
        local({
            hist.sample <- function(x, ...) "custom method"
            stopifnot(identical(graphics::hist(structure(1, class="sample")), "custom method"))
        })
        scores <- c(1, 2, 3)
        h <- hist(plot=FALSE, x=scores, breaks=c(0, 2, 4))
        stopifnot(identical(h$xname, "scores"), identical(h$counts, c(2L, 1L)))
        TRUE
    "#,
        )
        .unwrap();
    assert!(result.ends_with("[1] TRUE\n"), "{result}");
}
