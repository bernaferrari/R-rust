#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rbind_method_uses_the_inner_call_and_matrix_warning_uses_the_user_call() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
callOf <- function(expr) tryCatch(expr,warning=conditionCall)
stopifnot(identical(callOf(rbind(data.frame(a=1,b=2), 1:3)),
                    quote(rbind(deparse.level, ...))),
          identical(callOf(rbind(matrix(1:2,1), 1:3)),
                    quote(rbind(matrix(1:2,1), 1:3))))
"##,
        )
        .unwrap();
}
