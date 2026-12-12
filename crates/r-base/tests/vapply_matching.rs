#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn vapply_matches_before_forcing_and_forwards_named_dots() {
    Session::new()
        .eval_script(
            r##"
x <- list(simpleWarning("a"), simpleWarning("b"))
stopifnot(identical(vapply(x, inherits, what="warning", NA), c(TRUE, TRUE)))
counter <- 0L
f <- function(z, k, unused) { gc(); z + k }
a <- vapply(k = {counter <<- counter + 1L; 2L}, USE.NAMES = FALSE,
            FUN.V = 0L, FUN = f, X = c(a=1L, b=2L), unused = stop("unused"))
stopifnot(identical(a, 3:4), counter == 1L)
err <- tryCatch(vapply(X=stop("ran"), X=1, FUN=identity, 0), error=conditionMessage)
stopifnot(identical(err, 'formal argument "X" matched by multiple actual arguments'))
"##,
        )
        .unwrap();
}
