#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lm_returns_only_the_requested_model_components() {
    Session::try_new()
        .expect("initialize session")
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn additive_models_preserve_terms_and_reevaluate_data_and_na_actions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!("fixtures/lm-additive.R"))
        .unwrap();
}

#[test]
fn numeric_design_falls_back_for_reordered_and_classed_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- data.frame(y=c(4,2,7,1), a=c(1,4,3,2), b=c(4,6,2,7))
mf <- model.frame(y ~ a + b, d)
t <- attr(mf, "terms")
reordered <- mf[c("b","y","a")]
attr(reordered, "terms") <- t
stopifnot(identical(model.matrix(t, reordered), model.matrix(t, mf)),
          identical(model.matrix(t, mf),stats:::.mm.build(t,mf)))
f <- lm(y ~ a * b, d)
stopifnot(identical(attr(f$terms, "term.labels"), c("a","b","a:b")))
d$a <- factor(c("A","B","A","B"))
stopifnot(identical(lm(y~a,d)$xlevels$a, c("A","B")))
d$b[2] <- NaN
stopifnot(identical(rownames(na.omit(d)), c("1","3","4")))
"#,
        )
        .unwrap();
}

#[test]
fn empty_qr_input_returns_an_r_error_and_keeps_the_session_alive() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
msg <- tryCatch(.lm.fit(matrix(numeric(), 0, 2), numeric()), error=conditionMessage)
stopifnot(identical(msg, "0 (non-NA) cases"))
stopifnot(max(abs(.lm.fit(cbind(1, 1:4), 1:4)$coefficients - c(0,1))) < 1e-12)
"#,
        )
        .unwrap();
}

#[test]
fn qr_rejects_oversized_coefficient_matrices_before_fitting() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- matrix(1, 2, 1000); y <- matrix(2, 2, 1000); invisible(gc())")
        .unwrap();
    // Each input is 16 kB, but the coefficients alone need 8 MB.
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 1024 * 1024);
    let err = session.eval_script(".lm.fit(x, y)").unwrap_err();
    assert!(err.to_string().contains("memory limit exceeded"), "{err}");
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script("stopifnot(abs(.lm.fit(x[,1,drop=FALSE], y[,1])$coefficients - 2) < 1e-12)")
        .unwrap();
}
