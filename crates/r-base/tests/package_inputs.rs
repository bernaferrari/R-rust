#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn language_arguments_are_values_and_keep_only_actual_tags() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- quote(qty * price)[-1]
        stopifnot(identical(lapply(x,as.character),list("qty","price")))
        f <- function(s) { invisible(gc()); as.character(s) }
        stopifnot(identical(lapply(quote(f(a=one,two)), f), list("f", a="one", "two")))
    "#,
        )
        .unwrap();
}

#[test]
fn null_subscripts_retain_vector_type_and_empty_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        for(x in list(1:4,c(a="a"),list(),list(abc=1),as.raw(1:3),c(TRUE,FALSE),expression(a,b))) {
            stopifnot(identical(x[NULL],x[integer()]), length(x[NULL]) == 0L)
        }
        stopifnot(identical(list()[setdiff(NULL,c("a","b"))],list()))
    "#,
        )
        .unwrap();
}

#[test]
fn qualified_s3_method_registers_with_the_generics_package() {
    for provider_first in [true, false] {
        let mut s = Session::try_new().expect("initialize session");
        r_core::vfile::enable_browser_files(&mut s.heap);
        for (name, text) in [
            ("provider/DESCRIPTION", "Package: provider\nVersion: 1.0\n"),
            ("provider/NAMESPACE", "export(showcase)\n"),
            (
                "provider/R/f.R",
                "showcase <- function(x) UseMethod('showcase')\n",
            ),
            ("client/DESCRIPTION", "Package: client\nVersion: 1.0\n"),
            (
                "client/NAMESPACE",
                "S3method(provider::showcase, widget, describe)\n",
            ),
            ("client/R/f.R", "describe <- function(x) 'dispatched'\n"),
        ] {
            r_core::vfile::import_browser_file(
                &mut s.heap,
                &format!("library/{name}"),
                text.as_bytes().to_vec(),
            )
            .unwrap();
        }
        s.eval_script(".libPaths('/library')").unwrap();
        if provider_first {
            s.eval_script("invisible(loadNamespace('provider'))")
                .unwrap();
        }
        s.eval_script("invisible(loadNamespace('client'))").unwrap();
        if !provider_first {
            s.eval_script(
                "stopifnot(!isNamespaceLoaded('provider')); invisible(loadNamespace('provider'))",
            )
            .unwrap();
        }
        s.eval_script(
            r#"
        invisible(gc())
        stopifnot(identical(provider::showcase(structure(1,class="widget")),"dispatched"))
    "#,
        )
        .unwrap();
    }
}

#[test]
fn next_method_preserves_empty_matrix_margins_and_rebound_indices() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- ts(matrix(1:12, 6, 2), start=c(1980,2), frequency=4)
        expected <- attributes(x)
        x[c(2,5),] <- NA
        stopifnot(identical(expected, attributes(x)), sum(is.na(x)) == 4L)
        x[,2] <- 21:26
        stopifnot(identical(expected, attributes(x)),
                  identical(as.vector(x), c(1L,NA,3L,4L,NA,6L,21:26)))
        x[,] <- 0
        stopifnot(sum(x)==0, identical(expected, attributes(x)))
        `[<-.forward` <- function(x,i,j,value) { i <- 2; invisible(gc()); NextMethod() }
        z <- structure(matrix(1:6,3),class="forward")
        z[1,] <- 8L
        stopifnot(identical(unclass(z),matrix(c(1L,8L,3L,4L,8L,6L),3)))
    "#,
        )
        .unwrap();
}

#[test]
fn method_lookup_resolves_the_actual_generic_before_searching_for_methods() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        m <- getS3method("as.dendrogram","hclust")
        stopifnot(identical(environment(m), asNamespace("stats")),
                  identical(m, get("as.dendrogram.hclust", asNamespace("stats"))),
                  is.null(getS3method("as","dendrogram.hclust",optional=TRUE)),
                  identical(getAnywhere(as.dendrogram.hclust)$where,
                    c("registered S3 method for as.dendrogram from namespace stats",
                      "namespace:stats")))
        g <- function(x) UseMethod("g")
        g.default <- function(x) x
        alias <- function(x) UseMethod("g")
        stopifnot(identical(getS3method("alias","default"),g.default))
    "#,
        )
        .unwrap();
}
