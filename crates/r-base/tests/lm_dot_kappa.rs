#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lm_expands_dot_and_exact_kappa_uses_qr_factor() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"data(longley)
fm1 <- lm(Employed ~ ., data=longley)
cat(paste(names(coef(fm1)), collapse='|'), '\n', sep='')
cat(isTRUE(all.equal(23845862, kappa(fm1, exact=TRUE))), '\n', sep='')
"#,
        )
        .expect("longley dot/kappa probe");
    assert_eq!(
        output,
        "(Intercept)|GNP.deflator|GNP|Unemployed|Armed.Forces|Population|Year\nTRUE\n"
    );
}

#[test]
fn lm_preserves_non_syntactic_predictors_and_strips_terms_attributes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
names(swiss)[6] <- "Infant Mortality"
fit <- lm(Fertility ~ ., data = swiss)
stopifnot(identical(tail(names(coef(fit)), 1L), "`Infant Mortality`"),
          identical(names(fit$model), names(swiss)),
          identical(formula(fit), formula(fit$terms)),
          is.null(attr(formula(fit), "factors")),
          identical(environment(formula(fit)), environment(fit$formula)))
fit0 <- lm(Fertility ~ 1, data = swiss)
stopifnot(is.null(fit0$xlevels))
d <- data.frame(y = 1:6, x = factor(rep(c("a","b"),3)), z = 1:6)
names(d) <- c("y","a b","z z")
fit2 <- lm(y ~ `a b` + I(`z z`^2), data = d)
stopifnot(identical(fit2$xlevels, list("a b" = c("a","b"))))
"#,
        )
        .expect("lm preserves non syntactic predictors and strips terms attributes");
}

#[test]
fn multivariate_confidence_intervals_select_response_coefficients_in_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
fit <- lm(cbind(mpg, disp) ~ wt + hp, mtcars)
ci <- confint(fit)
stopifnot(identical(rownames(ci), c("mpg:(Intercept)", "mpg:wt", "mpg:hp",
                                    "disp:(Intercept)", "disp:wt", "disp:hp")))
for (p in list(1L, c(3, 1, 4), c("disp:hp", "mpg:wt"))) {
    stopifnot(identical(confint(fit, parm = p), ci[p, , drop = FALSE]))
}
empty <- lm(cbind(mpg, disp) ~ 0, mtcars)
stopifnot(identical(confint(empty), matrix(numeric(), 0L, 2L,
    dimnames = list(NULL, c("2.5 %", "97.5 %")))))
"#,
        )
        .expect("multivariate confidence intervals");
}
