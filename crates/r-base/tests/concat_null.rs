#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn concat_compacts_evaluated_nulls_before_method_dispatch() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## c() generic removes all NULL elements --- *but* the first --- before dispatch
c.foobar <- function(...) list("ok", ...)
foobar <- structure(list(), class = "foobar")
stopifnot(exprs = {
    identical(c(foobar, NULL, one=1,NULL), list("ok", foobar, one=1))
    identical(c(a = foobar, pi, NULL, b="B",NULL), list("ok", a = foobar, pi, b="B"))
    identical(c(a = foobar, b = NULL),     list("ok", a = foobar))
    identical(c(foobar, b = foobar),       list("ok", foobar, b=foobar))
    ## Back compatibly, w/ initial NULL, using c()'s default method:
    ##  ==> result has list() for foobar
    identical(c(NULL,     foobar, NULL, NULL, 1), c(  list(), 1))
    identical(c(NULL, b = foobar, NULL, NULL, 1), c(b=list(), 1))
    identical(c(a = NULL, b = foobar),                 list())
    identical(c(a = NULL, b = foobar, c = NULL),       list())
    identical(c(NULL, a = NULL, b = foobar, c = NULL), list())
})
## the first three cases failed in R <= 4.0.x


n <- 0L
drop <- function() { n <<- n + 1L; invisible(gc()); NULL }
keep <- function(x) { n <<- n + 1L; x }
c.foobar <- function(...) {
    stopifnot(n == 3L, identical(substitute(list(...))[[3]], 3))
    list(...)
}
stopifnot(identical(c(keep(foobar), drop(), one=keep(1+2), NULL), list(foobar, one=3)), n==3L)
c.foobar <- function(...) NextMethod("c")
stopifnot(identical(c(foobar, drop(), one=keep(1+2), NULL), list(one=3)), n==5L)
"##,
        )
        .unwrap();
}
