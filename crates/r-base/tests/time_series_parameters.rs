#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn time_series_parameters() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"local({
x <- matrix(1:6,2)
tsp(x) <- c(0,5,.2)
stopifnot(identical(tsp(x),c(0,5,.2)))
check <- function(v,n=2L) {
   x <- seq_len(n)
   tryCatch({attr(x,"tsp") <- v; "ok"},error=conditionMessage)
}
stopifnot(identical(check(c(1,2,-1)),"invalid time series parameters specified (0)"),
          identical(check(c(1,2,2)),"invalid time series parameters specified (1)"),
          identical(check(c(1,1,1),0L),"cannot assign 'tsp' to zero-length vector"),
          identical(check(c(1,2,NA_real_)),"ok"),
          identical(check(c(1,2+1e-6,1)),"ok"))
})"#,
        )
        .unwrap();
}
