#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_table_simulations_score_identical_draws() {
    Session::try_new().expect("initialize session").eval_script(r#"
f <- function(r,c,B) .Call(stats:::C_Fisher_sim,r,c,B)
h <- function(r,c,B,E) .Call(stats:::C_chisq_sim,r,c,B,E)
m <- matrix(c(7L,2L,5L,4L,9L,1L,2L,1L,7L),3L)
r <- rowSums(m); s <- colSums(m); e <- outer(r,s)/sum(m)
set.seed(202)
a <- f(r,s,5L)
seed <- .Random.seed
set.seed(202)
b <- h(as.integer(r),s,"5",{gc();e})
stopifnot(identical(seed,.Random.seed), identical(seed[2],20L),
          isTRUE(all.equal(a,c(-32.449968957422087,-32.855434065530254,-32.855434065530254,-32.267647400628128,-32.960794581188075),tolerance=1e-15)),
          identical(b,c(0.84908424908424907,1.684249084249084,1.684249084249084,0.43150183150183152,2.0183150183150182)),
          identical(f(r,s,0L),numeric()),identical(seed,.Random.seed))
set.seed(202)
stopifnot(identical(f(r,s,3.8),a[1:3]))
"#).unwrap();
}

#[test]
fn registered_deviance_preserves_response_attributes_and_scalar_weights() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
dev <- function(y,mu,wt) .Call(stats:::C_binomial_dev_resids,y,mu,wt)
y <- structure(matrix(0:1,1), note="matrix")
z <- dev(y,.25,{gc();1L})
stopifnot(identical(attributes(y),attributes(z)),
          identical(as.vector(z),2*log(c(1/.75,1/.25))),
          identical(y,structure(matrix(0:1,1),note="matrix")),
          identical(dev(numeric(),numeric(),1),numeric()),
          identical(dev(c(a=0,b=1),c(0,1),2),c(a=0,b=0)),
          identical(dev(c(FALSE,TRUE),.25,1),as.vector(z)),
          identical(quasi(variance="mu(1-mu)")$dev.resids(c(0,1),.25,1),as.vector(z)),
          identical(tryCatch(dev(1:3,1:2,1),error=conditionMessage),
                    "argument mu must be a numeric vector of length 1 or length 3"),
          identical(tryCatch(dev(1:3,1,1:2),error=conditionMessage),
                    "argument wt must be a numeric vector of length 1 or length 3"))
"#,
        )
        .unwrap();
}

#[test]
fn malformed_table_workspaces_fail_before_advancing_the_seed() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- function(r,c,B) .Call(stats:::C_Fisher_sim,r,c,B)
h <- function(r,c,B,E) .Call(stats:::C_chisq_sim,r,c,B,E)
set.seed(35)
seed <- .Random.seed
reject <- function(x) inherits(try(force(x),silent=TRUE),"try-error")
stopifnot(reject(f(1,1,1)),reject(f(c(1,2),c(1,3),1)),
          reject(f(c(NA,1),c(1,2),1)),reject(h(1:2,1:2,3,c(1,2))),
          reject(f(c(.Machine$integer.max,1),c(.Machine$integer.max,1),2)),
          reject(f(1:2,1:2,.Machine$integer.max)),
          identical(seed,.Random.seed))
"#,
        )
        .unwrap();
}
