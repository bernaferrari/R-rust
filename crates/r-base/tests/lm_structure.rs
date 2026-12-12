#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lm_returns_only_the_requested_model_components() {
    Session::new()
        .eval_script(
            r#"
set.seed(123)
x <- 1:20
y <- 5 + 6*x + rnorm(20)
fit <- lm(y ~ x)
fields <- c("coefficients", "residuals", "effects", "rank", "fitted.values",
            "assign", "qr", "df.residual", "xlevels", "call", "terms")
stopifnot(identical(names(fit), c(fields, "model")),
          identical(is.na(fit), setNames(rep(FALSE, 12L), names(fit))),
          identical(alias(fit)$Model, quote(y ~ x)),
          length(lm.influence(fit)$hat) == length(y),
          length(covratio(fit)) == length(y))
full <- lm(y ~ x, x=TRUE, y=TRUE)
lean <- lm(y ~ x, model=FALSE, qr=FALSE)
empty <- lm(y ~ 0, x=TRUE, y=TRUE)
stopifnot(identical(names(full), c(fields, "model", "x", "y")),
          identical(full$x, model.matrix(fit)),
          identical(full$y, model.response(fit$model)),
          identical(names(lean), fields[fields != "qr"]),
          !("x" %in% names(empty)), "y" %in% names(empty))
"#,
        )
        .unwrap();
}

#[test]
fn lm_preserves_component_order_after_row_omission_and_manova_keeps_its_call() {
    Session::new()
        .eval_script(
            r#"
d <- data.frame(a=c(4,6,NA,7,8), b=factor(c(1,1,2,2,2)), wt=1:5, off=c(1,4,8,2,5))
fit <- lm(a ~ b, data=d, weights=wt, offset=off, x=TRUE, y=TRUE)
stopifnot(identical(names(fit), c("coefficients", "residuals", "fitted.values",
    "effects", "weights", "rank", "assign", "qr", "df.residual", "na.action",
    "offset", "contrasts", "xlevels", "call", "terms", "model", "x", "y")),
    identical(names(fit$y), c("1","2","4","5")))
mm <- manova(cbind(mpg, disp) ~ factor(cyl), data=mtcars, y=TRUE)
stopifnot(identical(mm$call[[1L]], quote(manova)), is.matrix(mm$y),
          !("Y" %in% names(mm)), ncol(mm$y) == 2L)
"#,
        )
        .unwrap();
}
