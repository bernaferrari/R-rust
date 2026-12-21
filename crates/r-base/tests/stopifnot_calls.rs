#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn assertion_and_missing_object_calls_follow_the_promise_environment() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
capture <- function(x) tryCatch(x, error=identity)
one <- 1
bad <- try(stopifnot(3 < 4:5, 5:6 >= 5, 6:8 <= 7, one <<- 2), silent=TRUE)
absent <- capture(stopifnot(0 < 1:10, is.numeric(..vaporware..), stop("FOO!")))
pass <- function(x) x
f <- function() pass(stopifnot(FALSE))
g <- function() pass(stopifnot(is.numeric(absent_object)))
a <- capture(f())
b <- capture(g())
nested <- capture(stopifnot(stopifnot(FALSE)))
child <- capture(stopifnot(stopifnot(absent_object)))
explicit <- capture(stopifnot(stop("original")))
missing_fun <- capture(stopifnot(noSuchFn()))
stopifnot(identical(one, 1), inherits(bad, "try-error"),
          identical(as.character(bad), "Error : 6:8 <= 7 are not all TRUE\n"),
          is.null(conditionCall(attr(bad, "condition"))),
          inherits(absent, "objectNotFoundError"), is.null(conditionCall(absent)),
          identical(conditionCall(a), quote(f())), identical(conditionCall(b), quote(g())),
          is.null(conditionCall(nested)), is.null(conditionCall(child)),
          identical(conditionCall(explicit), quote(stopifnot(stop("original")))),
          identical(conditionCall(missing_fun), quote(noSuchFn())))
"##,
        )
        .unwrap();
}

#[test]
fn expression_forms_preserve_the_evaluation_call_and_target_environment() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
capture <- function(x) tryCatch(x, error=conditionCall)
a <- capture(stopifnot(exprs = { TRUE; is.numeric(missing_object) }))
b <- capture(stopifnot(exprObject=expression(missing_object)))
c <- capture(stopifnot(exprs={stop("from expression")}))
d <- capture(eval(quote(stopifnot(FALSE)),list()))
e <- capture(eval(quote(stopifnot(FALSE)),globalenv()))
f <- function() capture(stopifnot(exprs={FALSE}))
g <- function() capture(stopifnot(exprs={FALSE}, local=new.env()))
f_call <- f()
g_call <- g()
stopifnot(identical(a, quote(eval(cl, envir=envir))), identical(a,b),
          identical(c, quote(stopifnot(stop("from expression")))),
          identical(d, quote(eval(quote(stopifnot(FALSE)),list()))),
          is.null(e), identical(f_call, quote(f())), identical(g_call,a))
"##,
        )
        .unwrap();
}
