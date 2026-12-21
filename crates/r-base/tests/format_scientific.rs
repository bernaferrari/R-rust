#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn format_scientific_uses_gnu_scipen_and_mantissa_digits() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(format(12345, scientific=TRUE), "1.2345e+04"))
stopifnot(identical(format(12345, sci=TRUE), "1.2345e+04"))
stopifnot(identical(format(12345, scientific=FALSE), "12345"))
stopifnot(identical(format(12345, scientific=NA), "12345"))
stopifnot(identical(format(12345, scientific=5), "12345"))
stopifnot(identical(format(123456, scientific=-2), "123456"))
stopifnot(identical(format(0.000123, scientific=TRUE), "1.23e-04"))
stopifnot(identical(format(1e6, scientific=TRUE), "1e+06"))
stopifnot(identical(format(12345, scientific=TRUE, digits=3), "1.23e+04"))
stopifnot(identical(format(-0.0), "0"))
stopifnot(identical(format(5e-324), "4.940656e-324"))
stopifnot(identical(format(2.5e-312, digits=15), "2.49999999999863e-312"))
stopifnot(identical(sprintf('%g', 100000), '100000'))
stopifnot(identical(sprintf('%.7g', 1000000), '1000000'))
stopifnot(identical(sprintf('%g', 100000.5), '100000'))
stopifnot(identical(sprintf('%g', 100.5), '100.5'))
cat("ok\n")
"#;
    let output = session
        .eval_script(script)
        .expect("format scientific probe");
    assert_eq!(output, "ok\n");
}

#[test]
fn grouped_numbers_check_decimal_mark_collisions_in_each_format_call() {
    Session::try_new().expect("initialize session").eval_script(r#"
capture <- function(expr) {
    warnings <- character()
    value <- withCallingHandlers(expr, warning=function(w) {
        warnings <<- c(warnings,conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    list(value, warnings)
}
msg <- "'big.mark' and 'decimal.mark' are both '.', which could be confusing"
stopifnot(identical(capture(format(1005.24, big.mark=".")), list("1.005.24",msg)),
          identical(capture(prettyNum(c(1005.24, 100.22),big.mark=".")),list(c("1.005.24","100.22"),rep(msg,3L))),
          identical(capture(format(TRUE,big.mark=".")),list("TRUE",msg)),
          identical(capture(format("a",big.mark=".")),list("a",character())),
          identical(capture(format(42L,big.mark=c(a="."))),list("42",character())))
"#).unwrap();
}
