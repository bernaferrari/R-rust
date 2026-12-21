#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn glm_preserves_optional_fields_and_recovers_design_from_model_frame() {
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn binomial_design_and_zero_weight_subsets_match_gnu_r() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- seq_len(40)/10
y <- as.integer(seq_len(40) %% 5L > 2L)
v <- c(a=1.2,b=NA_real_,c=4.5)
stopifnot(identical(v[rep(TRUE,3)],v),
          identical(v[c(TRUE,FALSE,TRUE)],v[c(1,3)]))
check <- function(w, reference) {
    fit <- glm(y ~ x, weights=w, family=binomial())
    stopifnot(fit$converged, fit$iter == 4,
              max(abs(c(unname(coef(fit)),deviance(fit))-reference)) < 1e-10)
}
check(rep(1,40), c(-0.534293692986373,0.0625886538364909,53.7908822726678))
check(rep(c(0,1,1,2),10), c(-0.00697369265027461,-0.189768571722437,53.3871223812777))
"#,
        )
        .unwrap();
}

#[test]
fn dense_binomial_fit_matches_custom_family_callbacks() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- seq_len(40)/10
y <- as.integer(seq_len(40) %% 5L > 2L)
family <- binomial()
calls <- 0L
family$variance <- function(mu) {
    calls <<- calls + 1L
    mu * (1-mu)
}
standard <- glm(y ~ x, family=binomial())
custom <- glm(y ~ x, family=family)
stopifnot(calls == 2L * custom$iter)
for (key in c("coefficients","deviance","weights","residuals","effects","aic",
              "fitted.values","linear.predictors","R","qr","rank","iter")) {
    if (!identical(standard[[key]],custom[[key]])) stop(key)
}
"#,
        )
        .unwrap();
}
