#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn ts_unary_attrs_last_value_stopifnot_exprs_and_base_helpers_match_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
x <- ts(c(a = TRUE, b = FALSE, c = NA, d = TRUE), frequency = 4, start = 2000)
stopifnot(is.ts(!x), !is.ts(+x), !is.ts(-x))
y <- ts(c(a = 1, b = 2, c = 0, d = 4), frequency = 4, start = 2010)
stopifnot(!is.ts(!y), is.ts(+y), is.ts(-y))

pl <- pairlist(1)
stopifnot(is.list(pl) && is.pairlist(pl), !is.null(list()), is.null(pairlist()), !is.list(NULL))

8.5
stopifnot(.Last.value == 8.5)

stopifnot(exprs = {
    1 == 1
    2 == 2
})
e1 <- tryCatch(stopifnot(exprs = { 1 == 1; 2 == 3 }), error = conditionMessage)
stopifnot(identical(e1, "2 == 3 is not TRUE"))
e2 <- tryCatch(stopifnot("custom err" = FALSE), error = conditionMessage)
stopifnot(identical(e2, "custom err"))

stopifnot(identical(getNamespaceName("base"), "base"))
stopifnot(identical(getNamespaceName("stats"), "stats"))

vf <- Vectorize(function(a, b) a + b, "a")
stopifnot(identical(vf(1:3, 10), c(11, 12, 13)))
stopifnot(identical(rapply(list(1, list(2, "a")), function(x) x * 2, classes = "numeric"), c(2, 4)))
tf <- tempfile()
write(1:4, tf, ncolumns = 2)
stopifnot(identical(readLines(tf), c("1 2", "3 4")))
unlink(tf)

stopifnot(identical(women[[2, 1]], women[2, 1]))
stopifnot(identical(women[[1]], women$height))
cat("OK\n")
"#,
        )
        .expect("regtests batch b probe");
    assert!(output.ends_with("OK\n"), "unexpected output: {output:?}");
}
