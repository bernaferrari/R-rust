use r_base::session::Session;

#[test]
fn manova_summary_uses_anova_formatting_for_residuals_and_probabilities() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
set.seed(42)
fit <- manova(matrix(rnorm(20), , 2) ~ 1)
for (intercept in c(FALSE, TRUE)) {
    result <- summary(fit, intercept = intercept)
    expected <- capture.output(stats:::print.anova(result$stats))
    stopifnot(identical(capture.output(print(result, digits = 2L)), expected),
              !any(grepl("NA", expected, fixed = TRUE)))
}
"#,
        )
        .unwrap();
}
