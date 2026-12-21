#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn tracebacks_skip_only_requested_frames_and_dots_stay_lazy() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
f <- function(...) .traceback(0, max.lines=1)
g <- function(...) f(...)
x <- g("hello")
stopifnot(is.pairlist(x), length(x)==3L, identical(x[[2]], "f(...)"))
f <- function(...) .traceback(2, max.lines=1)
x <- g(
  'hello hello hello hello hello hello hello hello hello hello hello',
  'world world world world world world world world world world world'
)
stopifnot(length(x)==1L, is.character(x[[1]]), length(x[[1]])==1L,
          isTRUE(attr(x[[1]], "truncated")))
for(i in list(NA, NA_integer_, -1)) {
  msg <- tryCatch(.Internal(traceback(i)), error=conditionMessage)
  stopifnot(identical(msg, "invalid 'skip' value"))
}
f <- function(...) substitute(...)
stopifnot(is.null(f()), identical(g(a=1+2,b=stop()), quote(1+2)),
          identical(f(x), quote(x)), identical(f(x=2),2))
"##,
        )
        .unwrap();
}
