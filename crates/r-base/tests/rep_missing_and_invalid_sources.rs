#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rep_missing_and_invalid_sources() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
error <- function(x) tryCatch(force(x), error = identity)
failure <- function(x, text) {
    call <- substitute(x)
    e <- error(x)
    stopifnot(identical(conditionMessage(e), text), identical(conditionCall(e), call))
}
symbol <- "attempt to replicate an object of type 'symbol'"
failure(rep(each = 0, length.out = 1), symbol)
failure(rep(times = -1), symbol)
failure(rep(quote(a), each = 0), symbol)
failure(rep(quote(a + b)), "attempt to replicate an object of type 'language'")
failure(rep(quote), "attempt to replicate an object of type 'special'")
failure(rep(length), "attempt to replicate an object of type 'builtin'")
failure(rep(pairlist(x = 1), length.out = -1), "replication of pairlists is defunct")
failure(rep(each = -1, length.out = -1), "invalid 'length.out' argument")
failure(rep(1:2, each = 0, length.out = 1), "invalid 'each' argument")
stopifnot(is.null(rep()), identical(rep(1:2, each=0), integer()),
          identical(rep(1:2, each=0, length.out=0), integer()),
          identical(rep(integer(), each=0, length.out=1), NA_integer_),
          identical(rep(1:2, , 3), c(1L, 2L, 1L)),
          identical(rep(emptyenv()), emptyenv()))
unnamed <- function(e, call) {
    stopifnot(inherits(e, "missingArgError"), is.null(e$name),
              identical(conditionMessage(e), "argument is missing, with no default"),
              identical(conditionCall(e), call))
}
f <- function() rep(, times=stop("never forced"))
unnamed(error(rep(,2)), NULL)
unnamed(error(f()), quote(f()))
unnamed(error(eval(quote(expr=))), quote(eval(quote(expr=))))
named <- error((function(z) z)())
stopifnot(identical(named$name, quote(z)))
"##,
        )
        .unwrap();
}
