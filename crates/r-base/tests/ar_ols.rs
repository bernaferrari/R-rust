#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn ar_ols_and_predict_return_the_fitted_model_and_forecast_errors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
## ar.ols() - PR#17517
ar_ols <- ar.ols(lynx)
stopifnot(exprs = {
    is.list(pa <- predict(ar_ols, n.ahead = 2))# must *not* warn
    all.equal(ar_ols$var.pred, 592392.12774) # not a matrix
})
## .$var.pred had been a 1x1 matrix in R <= 3.5.2
psi <- function(x, n) .Call(stats:::C_ar2ma, x, n)
stopifnot(identical(psi(c(.5,-.25),5L),c(.5,0,-.125,-.0625,0)),
          identical(psi(numeric(),3L),numeric(3)),
          identical(psi(1:3,0L),numeric()),
          identical(psi(c(1,2,3),2L), c(1,3)))
fit <- ar.ols(lynx)
pred <- predict(fit, n.ahead=2)
stopifnot(inherits(fit,"ar"), fit$order==8L, is.null(dim(fit$var.pred)),
          identical(tsp(pred$pred),c(1935,1936,1)),
          identical(round(as.numeric(pred$pred),3),c(3025.831,2014.540)),
          identical(round(as.numeric(pred$se),4),c(769.6701,1106.0092)))
 "#,
        )
        .unwrap();
}
