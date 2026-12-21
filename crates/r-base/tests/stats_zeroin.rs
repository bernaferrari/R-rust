#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn zeroin_uses_cached_endpoints_and_returns_iteration_metadata() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
seen <- numeric()
f <- function(x) {
    seen <<- c(seen,x)
    gc()
    x^2 - 2
}
z <- .External2(stats:::C_zeroin2,f,0,2,-2,2,1e-10,100L)
stopifnot(identical(z[2],7), abs(z[1]-sqrt(2))<1e-12,
          z[3] > 5e-11, z[3] < 5.1e-11,
          identical(round(seen,6),c(1,1.333333,1.419048,1.414072,1.414213,1.414214,1.414214)))
never <- function(x) stop("re-evaluated endpoint")
stopifnot(identical(.External2(stats:::C_zeroin2,never,0,2,0,2,1e-6,3L),c(0,0,0)),
          identical(.External2(stats:::C_zeroin2,never,0,2,-2,0,1e-6,3L),c(2,0,0)))
seen <- numeric()
z <- .External2(stats:::C_zeroin2,f,0,2,-2,2,1e-10,1L)
stopifnot(identical(seen,c(1,4/3)),identical(z,c(4/3,-1,2-4/3)))
"#,
        )
        .unwrap();
}

#[test]
fn zeroin_validates_inputs_and_propagates_callback_errors() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(x) tryCatch(x,error=conditionMessage)
run <- function(f=sin,a=-1,b=1,fa=-1,fb=1,tol=1e-5,m=1L)
    .External2(stats:::C_zeroin2,f,a,b,fa,fb,tol,m)
stopifnot(identical(err(run("sin")),"attempt to minimize non-function"),
          identical(err(run(a=Inf)),"invalid 'xmin' value"),
          identical(err(run(b=NA_real_)),"invalid 'xmax' value"),
          identical(err(run(a=1)),"'xmin' not less than 'xmax'"),
          identical(err(run(fa=NA_integer_)),"NA value for 'f.lower' is not allowed"),
          identical(err(run(fb=NA_real_)),"NA value for 'f.upper' is not allowed"),
          identical(err(run(tol=0)),"invalid 'tol' value"),
          identical(err(run(m=NA)),"'maxiter' must be positive"),
          identical(err(run(function(x) TRUE)),"invalid function value in 'zeroin'"),
          identical(err(run(function(x) stop("callback"))),"callback"),
          identical(err(.External2(stats:::C_zeroin2,sin,-1,1,-1,1,0.1)),"Incorrect number of arguments (6), expecting 7 for 'zeroin2'"))
"#).unwrap();
}

#[test]
fn uniroot_reports_nonconvergence_and_extension_steps() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(x) tryCatch(x,error=conditionMessage)
f <- function(x) x^2 - 2
stopifnot(identical(err(uniroot(f,c(0,2),maxiter=0)),"'maxiter' must be positive"),
          identical(err(uniroot(f,c(0,2),tol=0)),"invalid 'tol' value"),
          identical(err(uniroot(f,c(0,2),maxiter=1,check.conv=TRUE)),"_NOT_ converged in 1 iteration"),
          identical(err(uniroot(function(x) if(x==0) NaN else x, c(-1,1),check.conv=TRUE)),
                    "convergence problem in zero finding: NA/NaN replaced by maximum positive value"))
z <- uniroot(function(x,target) x-target,c(1,2),target=4,extendInt="upX")
stopifnot(identical(z$root,4),identical(z$init.it,7L),identical(z$iter,8L))
z <- uniroot(function(x) 4469/x-572/(1-x), c(1e-6,1))
stopifnot(abs(z$root-0.88653)<1e-4)
"#).unwrap();
}
