#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn brent_keeps_callbacks_live_and_returns_the_abscissa() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
trace <- numeric()
target <- function(x) {
    trace <<- c(trace,x)
    gc()
    (x - 1.4)^2
}
z <- .External2(stats:::C_do_fmin,target,-3,10,1e-6)
stopifnot(abs(z-1.4) < 1e-12,
          identical(round(trace,6),c(1.965558,5.034442,0.068884,1.4,1.4,1.4)),
          abs(.External2(stats:::C_do_fmin,sin,1.75,7,1e-5) - 3*pi/2) < 1e-5)
fit <- optimise(function(x,k) -(x-k)^2,c(-3,6),k=2,maximum=TRUE)
stopifnot(identical(names(fit),c("maximum","objective")),
          abs(fit$maximum-2)<1e-12, abs(fit$objective)<1e-20)
"#,
        )
        .unwrap();
}

#[test]
fn brent_validates_arguments_and_propagates_errors() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(err(.External2(stats:::C_do_fmin,"sin",1,2,0.1)),"attempt to minimize non-function"),
          identical(err(.External2(stats:::C_do_fmin,sin,1,2)),"Incorrect number of arguments (3), expecting 4 for 'do_fmin'"),
          identical(err(optimize(sin,c(0,0))),"'xmin' not less than 'xmax'"),
          identical(err(optimize(sin,c(1,Inf))),"invalid 'xmax' value"),
          identical(err(optimize(sin,c(-Inf,1))),"invalid 'xmin' value"),
          identical(err(optimize(sin,c(1,2),tol=0)),"invalid 'tol' value"),
          identical(err(optimize(function(x)TRUE,c(1,2))),"invalid function value in 'optimize'"),
          identical(err(optimize(function(x)c(x,x),c(1,2))),"invalid function value in 'optimize'"),
          identical(err(optimize(function(x)stop('in fn'),c(1,2))),"in fn"),
          identical(err(bw.ucv(rep(3,3),4)),"'xmin' not less than 'xmax'"))
"#).unwrap();
}

#[test]
fn brent_replaces_non_finite_values_with_distinct_warnings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
check <- function(value,expected) {
    count <- 0L
    result <- withCallingHandlers(.External2(stats:::C_do_fmin,function(x)value,0,1,0.25),
        warning=function(w) {
            stopifnot(identical(conditionMessage(w),expected))
            count <<- count + 1L
            invokeRestart("muffleWarning")
        })
    stopifnot(count==4L, round(result,6)==0.854102)
}
check(NA_integer_,"NA replaced by maximum positive value")
check(NaN,"NA/NaN replaced by maximum positive value")
check(Inf,"Inf replaced by maximum positive value")
check(-Inf,"-Inf replaced by maximally negative value")
"#,
        )
        .unwrap();
}
