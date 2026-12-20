#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn special_callback_dots() {
    Session::new()
        .eval_script(
            r##"
err <- function(x) tryCatch(force(x), error=function(c) list(conditionCall(c), conditionMessage(c)))
bad <- "'...' used in an incorrect context"
fun <- quote(FUN(X[[i]], ...))
stopifnot(
    identical(err(lapply(1:2, missing)), list(fun, "2 arguments passed to 'missing' which requires 1")),
    identical(err(lapply(1:2, return)), list(fun, "multi-argument returns are not permitted")),
    identical(err(lapply(1:2, substitute)), list(quote(lapply(1:2, substitute)), bad)),
    identical(err(vapply(1:2, substitute, 1L)), list(quote(vapply(1:2, substitute, 1L)), bad)),
    identical(err(lapply(1:2, `if`, 1, 2)), list(quote(lapply(1:2, `if`, 1, 2)), bad)),
    identical(err(lapply(1:2, `{`)), list(quote(lapply(1:2, `{`)), bad)),
    identical(lapply(1:2, switch, 11, 22), list(11, 22)),
    identical(lapply(list(1:3, 3:5), `[[`, 2L), list(2L, 4L))
)
direct <- function(...) return(...)
unknown <- function() missing(doesNotExist)
test <- function(x, ...) c(missing("x"), missing("..."), missing("..1"))
check <- function(...) list(if(FALSE) ... else TRUE, FALSE && ..., TRUE || ...,
    expression(...), substitute(...), quote(...), list(...))
stopifnot(
    identical(err(direct(1)), list(quote(direct(1)), bad)),
    identical(err(return(1, 2)), list(quote(return(1, 2)), "multi-argument returns are not permitted")),
    identical(err(missing()), list(quote(missing()), "0 arguments passed to 'missing' which requires 1")),
    identical(err(missing(1)), list(quote(missing(1)), "invalid use of 'missing'")),
    identical(err(unknown()), list(quote(unknown()), "'missing(doesNotExist)' did not find an argument")),
    identical(test(), c(TRUE, TRUE, TRUE)),
    identical(test(1,2), c(FALSE, FALSE, FALSE)),
    identical(check(1,2), list(TRUE, FALSE, TRUE, expression(...), 1, quote(...), list(1, 2)))
)
"##,
        )
        .unwrap();
}

#[test]
fn substitution_uses_first_named_binding_without_forcing_the_expression() {
    Session::new()
        .eval_script(
            r#"
bindings <- pairlist(x=3L, x=9L, y=4L)
expected <- quote(3L + 4L)
stopifnot(
    identical(substitute(x + y, bindings), expected),
    identical(substitute(x + y, as.list(bindings)), expected),
    identical(methods::substituteDirect(quote(x + y), bindings), expected),
    identical(substitute(x, NULL), quote(x)),
    identical(tryCatch(substitute(x, 42L), error=conditionMessage), "invalid environment specified")
)
f <- function(x) substitute(x, { gc(); environment() })
stopifnot(identical(f(stop("must stay lazy")), quote(stop("must stay lazy"))))
"#,
        )
        .unwrap();
}
