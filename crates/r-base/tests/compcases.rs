#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn registered_external_compcases_forces_each_argument_once() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
s <- stats:::C_compcases
x <- c(1, NA_real_, 3)
y <- c(NA, TRUE, TRUE)
expected <- c(FALSE, FALSE, TRUE)
n <- 0L
step <- function(value) {n <<- n + 1L; invisible(gc()); value}
stopifnot(identical(s$numParameters, -1L),
          identical(.External(s, x), c(TRUE, FALSE, TRUE)),
          identical(.External(s$address, x=x, y=y), expected),
          identical(.External(s, data.frame(x,y)), expected),
          identical(.External(s, matrix(c(x,y), nrow=3L)), expected),
          identical(.External(s, integer()), logical()),
          identical(.External(step(s), step(x), step(y)), expected), n == 3L,
          identical(.External(step(s), step(x), PACKAGE=step("stats"), step(y)), expected),
          n == 7L)
"#,
        )
        .unwrap();
}

#[test]
fn compcases_errors_keep_caller_and_registration_failures_distinct() {
    Session::try_new().expect("initialize session").eval_script(r#"
s <- stats:::C_compcases
f <- function(...) .External(s,...)
empty <- tryCatch(f(), error=identity)
bad <- tryCatch(f(1:2, 1:3), error=identity)
stopifnot(identical(conditionMessage(empty), "no input has determined the number of cases"),
          identical(conditionCall(empty), quote(f())),
          identical(conditionMessage(bad), "not all arguments have the same length"),
          identical(conditionCall(bad), quote(f(1:2,1:3))))
msg <- function(x) tryCatch({force(x); "unexpected success"}, error=conditionMessage)
n <- 0L
step <- function() {n <<- n+1L; 1:3}
failed <- tryCatch(.External("compcases", step(), PACKAGE="stats"),error=identity)
stopifnot(n==1L, identical(conditionCall(failed), quote(.External("compcases",step(),PACKAGE="stats"))),
          identical(conditionMessage(failed), '"compcases" not available for .External() for package "stats"'),
          identical(msg(.External("compcases", 1:3)), 'C symbol name "compcases" not in load table'),
          identical(msg(.External2("compcases", 1:3, PACKAGE="stats")), conditionMessage(failed)),
          identical(msg(.External(s, PACKAGE=1L, stop("later"))), "later"),
          identical(msg(.External2(s, stop("before invocation"))), "before invocation"))
"#).unwrap();
}
