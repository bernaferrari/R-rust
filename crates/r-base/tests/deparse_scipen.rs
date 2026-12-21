#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn numeric_source_uses_the_session_penalty_and_a_decimal_point() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
options(scipen=999L, OutDec=",")
stopifnot(identical(deparse(1e9), "1000000000"),
          identical(deparse(c(a=1e9, b=1.05)), "c(a = 1000000000, b = 1.05)"),
          identical(deparse(1e9+1e9i), "1000000000+1000000000i"),
          identical(deparse(complex(real=Inf,imaginary=1e9)), "Inf+1000000000i"),
          identical(as.character(expression(1.05,1e9)), c("1.05","1000000000")),
          identical(toString(expression(1.05,1e9)), "1.05, 1000000000"),
          identical(paste(1.05), "1,05"))
options(scipen=-9L)
stopifnot(identical(deparse(quote(f(1.05))), "f(1.05e+00)"),
          identical(deparse(1e9, control="digits17"), "1000000000"),
          identical(deparse(1e9, control="hexNumeric"), "0x1.dcd65p+29"))
options(scipen=0L)
stopifnot(identical(deparse(1e9), "1e+09"))
"#,
        )
        .unwrap();
}
