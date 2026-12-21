#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_time_series_replacement_names_the_method_and_keeps_the_object() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
xx <- x <- ts(1:6, frequency=7)
i <- 8L
e <- tryCatch(x[i] <- 40 + 2, error=identity)
stopifnot(identical(x,xx),
          identical(conditionMessage(e), "only replacement of elements is allowed"),
          identical(deparse(conditionCall(e)), "`[<-.ts`(`*tmp*`, i, value = 42)"))
e <- tryCatch(`[<-`(x, 8, value=1 + 3), error=identity)
stopifnot(identical(deparse(conditionCall(e)), "`[<-.ts`(x, 8, value = 1 + 3)"))
x[2] <- 99L
stopifnot(identical(tsp(x),tsp(xx)), x[2] == 99L)
"#,
        )
        .unwrap();
}

#[test]
fn replacement_calls_preserve_lazy_subscripts_rhs_expressions_and_argument_tags() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
seen <- NULL
`[<-.probe` <- function(x, i, j, value) {
    gc()
    seen <<- list(deparse(sys.call()), substitute(i), substitute(value), missing(j), missing(value),
                  typeof(sys.call()[[4L]]))
    x
}
x <- structure(1:3, class="probe")
x[stop("index")] <- 40 + 2
stopifnot(identical(seen, list('`[<-.probe`(`*tmp*`, stop("index"), value = 42)',
                               quote(stop("index")), quote(40+2), TRUE, FALSE, "promise")))
invisible(`[<-`(x,1,40+2))
stopifnot(identical(seen[[1]], "`[<-.probe`(x, 1, 40 + 2)"),
          !seen[[4]], seen[[5]], identical(seen[[6]], "language"))
"#,
        )
        .unwrap();
}
