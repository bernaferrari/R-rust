#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn resid_dispatches_as_residuals_including_positional_arguments() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        stopifnot(identical(resid,residuals))
        residuals.foo <- function(object, ...) list(.Generic,...)
        resid.foo <- function(object, ...) "wrong"
        stopifnot(identical(resid(structure(list(),class="foo"),"response",flag=TRUE),
                            list("residuals","response",flag=TRUE)),
                  is.null(resid(list(y=4,fitted.values=2))))
        x <- rep(0:1,10)
        y <- rep(c(0,1,1,0,1),4)
        a <- glm(y~x, family=binomial())
        b <- glm(y~x, family=binomial("log"))
        stopifnot(isTRUE(all.equal(resid(a,"pearson"),resid(b,type="pearson"))),
                  isTRUE(all.equal(unname(resid(a,"pearson")), (y-.6)/sqrt(.24))),
                  !isTRUE(all.equal(resid(a,"working"),resid(b,"working"))))
    "#,
        )
        .unwrap();
}
