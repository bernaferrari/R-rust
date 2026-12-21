#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn only_matrix_bind_coalesces_recycling_warnings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
warningsOf <- function(expr) {
    out <- character()
    withCallingHandlers(expr,warning=function(w) {
        out <<- c(out,conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    out
}
x <- matrix(1:4, 1)
stopifnot(identical(warningsOf(rbind(x, 5:7, 8:9, 11:18)),
                    "number of columns of result is not a multiple of vector length (arg 2)"),
          identical(warningsOf(cbind(t(x), 5:7, 8:9, 11:18)),
                    "number of rows of result is not a multiple of vector length (arg 2)"),
          length(warningsOf(rbind(data.frame(a=1,b=2,c=3,d=4), 5:7, 8:9, 11:18))) == 2)
"##,
        )
        .unwrap();
}
