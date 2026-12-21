#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn stats_integration_and_bartlett_correction_match_gnu() {
    Session::try_new().expect("initialize session").eval_script(r#"
integrate_once <- function(x, xi, lag) .Call(stats:::C_intgrt_vec,x,xi,lag)
bartlett <- function(x, lag) .Call(stats:::C_pp_sum,x,lag)
stopifnot(identical(integrate_once(1:4, c(10L,20L), 2L),c(10,20,11,22,14,26)),
          identical(integrate_once(numeric(),42,1L),42),
          identical(integrate_once(c(NA_real_,2),0,1),c(0,NA_real_,NA_real_)),
          identical(bartlett(c(2,1,3,4),1L),17/4),
          identical(bartlett(1:4,0L),0), is.nan(bartlett(numeric(),1L)))
m <- matrix(1:12,6,2)
a <- ts(1:6, start=c(1990,1),frequency=4)
stopifnot(identical(diffinv(1:3, differences=2, xi=c(5,8)),c(5,8,12,18,27)),
          identical(diffinv(m,lag=2), cbind(c(0,0,1,2,4,6,9,12),c(0,0,7,8,16,18,27,30))),
          identical(as.numeric(diffinv(a)),c(0,1,3,6,10,15,21)),identical(end(diffinv(a)),end(a)),
          identical(tryCatch(diffinv(1:3,xi=1:2),error=conditionMessage),"'xi' does not have the right length"),
          identical(tryCatch(PP.test(m),error=conditionMessage),"x is not a vector or univariate time series"))
"#).unwrap();
}

#[test]
fn integration_rejects_invalid_lengths_before_copying_the_prefix() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        step <- function(xi, lag) .Call(stats:::C_intgrt_vec, 1:3, xi, lag)
        for (bad in list(-1L, NA_integer_, 2L, 2147483647L)) {
            stopifnot(inherits(try(step(0, bad), silent=TRUE), "try-error"))
        }
        stopifnot(identical(step(1, 1L), c(1,2,4,7)))
    "#,
        )
        .unwrap();
}
