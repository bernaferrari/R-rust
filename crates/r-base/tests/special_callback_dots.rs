#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn special_callback_dots() {
    Session::try_new().expect("initialize session")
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn substitution_reads_active_bindings_in_order_and_roots_results() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
e <- new.env()
n <- 0L
makeActiveBinding("x", function() { gc(); n <<- n + 1L; n }, e)
makeActiveBinding("err", function() stop("read error"), e)
msg <- function(x) tryCatch(x, error=conditionMessage)
stopifnot(identical(substitute(f(x, g(x), x), e), quote(f(1L, g(2L), 3L))),
          identical(methods::substituteDirect(quote(h(x,x)), e), quote(h(4L,5L))),
          identical(msg(substitute(err,e)), "read error"),
          identical(msg(methods::substituteDirect(quote(err),e)), "read error"))
"#,
        )
        .unwrap();
}

#[test]
fn substitution_splices_only_local_dots_and_preserves_unforced_expressions() {
    Session::try_new().expect("initialize session")
        .eval_script(r#"
msg <- function(x) tryCatch(x,error=conditionMessage)
outer <- function(...) (function() substitute(list(...)))()
capture <- function(...) substitute(f(..., ...))
stopifnot(
    identical(outer(1,2),quote(list(...))),
    identical(capture(a=stop()), quote(f(a=stop(),a=stop()))),
    identical(substitute(f(...,x),pairlist(...=NULL,x=1)),quote(f(1))),
    identical(msg(substitute(list(...),list(...=1))),"'...' used in an incorrect context"),
    identical(msg(substitute(...,list(...=1))),"'...' used in an incorrect context"),
    identical(substitute(),quote(expr=)),
    identical(as.character(substitute()),""),
    identical(msg(substitute(x, list(x=1), a=stop(), b=2)), "unused arguments (a = stop(), b = 2)"),
    identical(msg(substitute(ex=x, e=list(x=2))), 'formal argument "expr" matched by multiple actual arguments')
)
"#).unwrap();
}
