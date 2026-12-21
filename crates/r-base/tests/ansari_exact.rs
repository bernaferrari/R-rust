#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn ansari_exact_ranks_and_bounded_errors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
            p <- function(x,m,n) .Call(stats:::C_pAnsari,x,m,n)
            q <- function(x,m,n) .Call(stats:::C_qAnsari,x,m,n)
            stopifnot(identical(p(1:6,2,3),c(0,.1,.5,.8,1,1)),
                      identical(p(3:8,3,2),c(0,.2,.5,.9,1,1)),
                      identical(p(c(2-1e-9,2-1e-6),2,3),c(.1,0)),
                      identical(q(c(0,.1,.25,.5,.75,.9,1),2,3),c(2,2,3,3,4,5,5)),
                      identical(q(c(0,.2,.25,.5,.75,.9,1),3,2),c(4,4,5,5,6,6,7)),
                      identical(q(c(0,.1,1),0,5),c(0,0,0)),
                      identical(p(numeric(),3,2),numeric()))
            fails <- function(x) inherits(try(x,silent=TRUE),"try-error")
            stopifnot(fails(q(NaN,1,1)), fails(q(-1,1,1)), fails(q(1.1,1,1)),
                      fails(p(1,-1,2)), fails(p(1,NA,1)), fails(p(1,2,1e6)),
                      fails(p(1,1e9,1)), fails(p(1,1,1e9)), q(.5,2,3)==3)
            "#,
        )
        .unwrap();
}
