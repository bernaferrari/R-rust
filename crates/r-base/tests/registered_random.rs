#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_generators_share_the_public_stream_with_native_parameters() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
compare <- function(native, public, type="double") {
    set.seed(782)
    got <- force(native)
    state <- .Random.seed
    set.seed(782)
    expected <- force(public)
    stopifnot(identical(typeof(got), type), is.null(attributes(got)),
              identical(as.double(got), as.double(expected)), identical(state, .Random.seed))
}
n <- setNames(1:6,letters[1:6])
compare(.Call(stats:::C_rbeta, n,2,3), rbeta(6L,2,3))
compare(.Call(stats:::C_rbinom,n,6,.3),rbinom(6L,6,.3),"integer")
compare(.Call(stats:::C_rcauchy,n,0,2),rcauchy(6L,0,2))
compare(.Call(stats:::C_rchisq,n,5),rchisq(6L,5))
compare(.Call(stats:::C_rexp,n,2),rexp(6L,rate=.5))
compare(.Call(stats:::C_rf,n,5,7),rf(6L,5,7))
compare(.Call(stats:::C_rgamma,n,3,2),rgamma(6L,3,scale=2))
compare(.Call(stats:::C_rgeom,n,.3),rgeom(6L,.3),"integer")
compare(.Call(stats:::C_rhyper,n,7,8,4),rhyper(6L,7,8,4),"integer")
compare(.Call(stats:::C_rlnorm,n,0,1),rlnorm(6L,0,1))
compare(.Call(stats:::C_rlogis,n,1,2),rlogis(6L,1,2))
compare(.Call(stats:::C_rnbinom,n,3,.4),rnbinom(6L,3,.4),"integer")
compare(.Call(stats:::C_rnbinom_mu,n,3,4),rnbinom(6L,3,mu=4))
compare(.Call(stats:::C_rnchisq,n,4,1),rchisq(6L,4,ncp=1))
compare(.Call(stats:::C_rnorm,n,c(a=1,b=2),c(0,2,1)),rnorm(6L,c(1,2),c(0,2,1)))
compare(.Call(stats:::C_rpois,n,3),rpois(6L,3),"integer")
compare(.Call(stats:::C_rt,n,8),rt(6L,8))
compare(.Call(stats:::C_runif,n,0,3),runif(6L,0,3))
compare(.Call(stats:::C_rweibull,n,2,3),rweibull(6L,2,3))
"#,
        )
        .unwrap();
}

#[test]
fn registered_generators_validate_recycle_and_publish_after_the_warning() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
set.seed(782)
before <- .Random.seed
err <- function(expr) tryCatch(expr, error=conditionMessage)
for(n in list(NULL, -1, -0.5, NA_integer_,Inf,NaN,list(1)))
    stopifnot(identical(err(.Call(stats:::C_rnorm,n,0,1)), "invalid arguments"))
for(p in list(NULL, factor("a"), "a", list(1), 1+0i, raw(1)))
    stopifnot(identical(err(.Call(stats:::C_rpois,0L,p)), "invalid arguments"))
stopifnot(identical(err(.Call(stats:::C_runif,3,0)),
                    "Incorrect number of arguments (2), expecting 3 for 'runif'"),
          identical(.Call(stats:::C_rpois,integer(),3),integer()),
          identical(.Call(stats:::C_rnbinom_mu,0L,3,4),numeric()),
          identical(.Call(stats:::C_rnorm,"3",1:2,FALSE),c(1,2,1)),
          identical(.Call(stats:::C_rnorm,3.5,1:2,FALSE),c(1,2,1)),
          identical(.Call(stats:::C_rnorm,list("a","b"),TRUE,FALSE),c(1,1)),
          identical(.Random.seed,before))
warned <- function(expr) {
    count <- 0L
    ans <- withCallingHandlers(expr,warning=function(w){
        count <<- count + 1L
        stopifnot(identical(conditionMessage(w),"NAs produced"), identical(.Random.seed,before))
        gc()
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(count,1L))
    ans
}
stopifnot(identical(warned(.Call(stats:::C_rpois,4,numeric())),rep(NA_integer_,4L)),
          identical(warned(.Call(stats:::C_rnorm,2,1,numeric())),rep(NA_real_,2L)),
          identical(warned(.Call(stats:::C_rbinom,4,c(2,-1,3e9,-1),1)),c(2,NA_real_,3e9,NaN)),
          identical(.Random.seed,before))
ans <- warned(.Call(stats:::C_rpois,5,c(3L,-1L,NA)))
stopifnot(identical(ans,c(2L,NA_integer_,NA_integer_,2L,NA_integer_)),
          !identical(.Random.seed,before))
"#,
        )
        .unwrap();
}

#[test]
fn registered_generator_checks_the_allocation_before_consuming_the_seed() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("set.seed(782); before <- .Random.seed; routine <- stats:::C_runif")
        .unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 128_000);
    let error = session.eval_script(".Call(routine,1e6,0,1)").unwrap_err();
    assert!(
        error.to_string().contains("memory limit exceeded"),
        "{error}"
    );
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script("stopifnot(identical(.Random.seed,before))")
        .unwrap();
}
