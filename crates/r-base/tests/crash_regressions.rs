#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn empty_pmin_empty_matrix_and_dots_substitute_do_not_crash() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
stopifnot(identical(pmin(character(0), "a"), character(0)))
stopifnot(identical(pmax("a", character(0)), character(0)))

mc <- matrix(character(0), 2, 2)
stopifnot(identical(dim(mc), c(2L, 2L)), is.character(mc), all(is.na(mc)))
mi <- matrix(integer(0), 2, 2)
stopifnot(identical(dim(mi), c(2L, 2L)), is.integer(mi), all(is.na(mi)))
ml <- matrix(list(), 2, 2)
stopifnot(identical(dim(ml), c(2L, 2L)), is.list(ml), all(vapply(ml, is.null, logical(1))))

f <- function(x, ...) h(g(x, ...))
g <- function(x, ...) x
h <- function(...) substitute(list(...))
stopifnot(identical(deparse(f(1)), "list(g(x, ...))"))
cat("OK\n")
"#,
        )
        .expect("crash regressions");
    assert_eq!(output, "OK\n");
}
