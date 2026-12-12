#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn glm_preserves_optional_fields_and_recovers_design_from_model_frame() {
    Session::new()
        .eval_script(
            r#"
d <- data.frame(y=c(1,3,5,4),x=1:4)
f <- glm(y~x,data=d)
expected <- c("coefficients", "residuals", "fitted.values", "effects", "R",
"rank", "qr", "family", "linear.predictors", "deviance", "aic",
"null.deviance", "iter", "weights", "prior.weights", "df.residual",
"df.null", "y", "converged", "boundary", "model", "call", "formula",
"terms", "data", "offset", "control", "method", "contrasts",
"xlevels")
stopifnot(identical(names(f),expected),
          identical(f$data,d),is.null(f$offset),is.null(f$contrasts),
          identical(model.matrix(f),model.matrix(y~x,d)))
g <- glm(y~x,data=d,model=FALSE,x=TRUE,y=FALSE)
stopifnot(is.null(g$model),is.null(g$y),identical(g$x,model.matrix(g)),
          identical(model.matrix(g),model.matrix(f)))
x <- d$x
y <- d$y
h <- glm(y~x)
stopifnot(identical(h$data,environment(h$formula)))
"#,
        )
        .unwrap();
}
