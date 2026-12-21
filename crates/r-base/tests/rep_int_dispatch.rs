#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rep_int_dispatch() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
x <- structure(1:2,class="apple")
n <- 0L
tick <- function(v) {n <<- n+1L; invisible(gc()); v}
hit <- function(x, times) {
    invisible(gc())
    list(.Generic, .Method, .Class, substitute(x), substitute(times), unclass(x), times)
}
rep.int.apple <- hit
rep.apple <- hit
stopifnot(identical(rep.int(tick(x),tick(2L)),list("rep.int","rep.int.apple","apple",x,2L,1:2,2L)),n==2L)
rm(rep.int.apple)
stopifnot(identical(rep.int(tick(x),tick(3L)),list("rep","rep.apple","apple",x,3L,1:2,3L)),n==4L)
rep.int.factor <- function(x, times) list(.Generic, .Method, as.character(x), times)
stopifnot(identical(rep.int(factor("a"),2L),list("rep.int","rep.int.factor","a",2L)))
rm(rep.int.factor)
f <- factor(c(first="a",second="b"))
stopifnot(identical(rep.int(f, 2L), factor(c("a","b","a","b"))))
e <- tryCatch(rep.int(quote(expr=), 2L), error=identity)
stopifnot(inherits(e,"missingArgError"),is.null(e$name))
"##,
        )
        .unwrap();
}

// Safety boundary: GNU R can run quoted language operands during its
// two method probes. The portable evaluator treats these as data.
#[test]
fn replication_does_not_execute_quoted_values() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        hits <- 0L
        bad <- quote({ hits <<- hits + 1L; 1L })
        stopifnot(inherits(tryCatch(rep.int(bad, 2L), error=identity), "error"),
                  inherits(tryCatch(rep.int(1L, bad), error=identity), "error"))
        rep.int.apple <- function(x, times) times
        x <- structure(1L, class="apple")
        stopifnot(identical(rep.int(x, bad), bad), hits == 0L)
    "#,
        )
        .unwrap();
}
