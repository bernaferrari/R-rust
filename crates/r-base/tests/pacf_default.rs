#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn pacf_uses_stats_default_and_named_structure_data() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(identical(do.call(pacf,list(lynx,plot=FALSE))$series, deparse1(lynx)))
v <- pacf(ts(1:6,frequency=2),lag.max=1,plot=FALSE)
stopifnot(identical(v$lag,array(0.5,c(1,1,1))),
          identical(dim(v$acf), c(1L,1L,1L)), v$n.used==6L)
stopifnot(identical(tryCatch(pacf(1:4,lag.max=0,plot=FALSE),error=conditionMessage),
          "'lag.max' must be at least 1"))
stopifnot(identical(structure(class="test",.Data=1), structure(1,class="test")),
          identical(structure(.D=2,x="x"),structure(2,x="x")))
count <- 0L
msg <- tryCatch(structure(.Data={count <<- 1L;2}, .Data=3),error=conditionMessage)
stopifnot(count==0L,identical(msg,'formal argument ".Data" matched by multiple actual arguments'))
f <- function(x) pacf(x, lag.max=1, plot=FALSE, na.action=function(y) {gc();y})
stopifnot(identical(f(1:2)$acf, array(-0.5,c(1,1,1))))
"##,
        )
        .unwrap();
}

#[test]
fn pacf_rejects_out_of_range_registered_lag_without_allocating() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
for(lag in c(0,NA,Inf,2,1e18)) {
    err <- tryCatch(.Call(stats:::C_pacf1,c(1,.5),lag),error=identity)
    stopifnot(inherits(err,"error"))
}
"##,
        )
        .unwrap();
}
