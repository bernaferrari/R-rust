#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn call_empty_replacement() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- call("round", 10.5)
before <- x
msg <- tryCatch({x[] <- NULL}, error=conditionMessage)
stopifnot(identical(msg, "result is zero-length and so cannot be a language object"),
          identical(x, before), is.null(x[0L]))
x[2L] <- NULL
stopifnot(identical(x, quote(round())))
y <- quote(f(a = 1))
msg2 <- tryCatch({y[1:2] <- NULL}, error=conditionMessage)
stopifnot(identical(msg2, msg), identical(y, quote(f(a = 1))))
"#,
        )
        .unwrap();
}
