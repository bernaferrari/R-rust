#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registration_errors_belong_to_the_primitive_and_not_the_handler() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
check <- function(expr) {
    actual <- tryCatch(expr, error=conditionCall)
    stopifnot(identical(actual, substitute(expr)))
}
check(.External2(stats:::C_modelmatrix, NULL))
check(.External(stats:::C_modelmatrix, NULL))
check(.Call(stats:::C_rnorm, 1))
check(.Call(stats:::C_modelmatrix, 1, 2))
check(.C(stats:::C_loess_raw, 1))
check(.Fortran(stats:::C_hclust, 1))
check(.Call(NULL))
check(.Call(stats:::C_rnorm, 1, , 3))
check(.Call(name=stats:::C_rnorm,1))
check(.Call())
user_error <- function() stop("oops")
e <- tryCatch(.Call(stats:::C_rnorm,user_error()), error=identity)
stopifnot(identical(conditionCall(e), quote(user_error())))
"#,
        )
        .unwrap();
}
