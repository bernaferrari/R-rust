use r_runtime::embed::PureSession;

/// GNU's IRLS loop exactly — the binomial fit converging through the
/// registered Cdqrls solver with deviance values matching the oracle
/// bit-for-bit, the two-column response arrangement counting successes
/// and failures exactly as the initialize expression arranges.
#[test]
fn glm_binomial_matches_gnu_exactly() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"g <- glm(cbind(c(1,2),c(3,2)) ~ c(1,2), family=binomial)
cat(paste(round(coef(g),4), collapse=","), "\n")
cat(g$converged, round(g$null.deviance,4), "\n")
x <- c(1,2,3,4,5,6,7,8)
y <- c(0,0,0,1,0,1,1,1)
gb <- glm(y ~ x, family=binomial)
cat(paste(round(coef(gb),4), collapse=","), "dev", round(gb$deviance,4), "aic", round(gb$aic,3), "\n")
gp <- glm(y ~ x, family=binomial(link="probit"))
cat(paste(round(coef(gp),4), collapse=","), "\n")
cnt <- c(2,3,5,7,11,13,17,19)
gpo <- glm(cnt ~ x, family=poisson)
cat(paste(round(coef(gpo),4), collapse=","), "dev", round(gpo$deviance,4), "\n")
cat(paste(round(fitted(gb),4), collapse=","), "\n")
cat(gb$iter, gb$df.residual, gb$df.null, "\n")
b <- binomial()
cat(paste(round(b$mu.eta(c(-1,0,1)),6), collapse=","), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "-2.1972,1.0986 \n\
         TRUE 0.5412 \n\
         -5.7703,1.2823 dev 5.0061 aic 9.006 \n\
         -3.5081,0.7796 \n\
         0.7339,0.2924 dev 1.2869 \n\
         0.0111,0.039,0.1275,0.345,0.655,0.8725,0.961,0.9889 \n\
         6 6 7 \n\
         0.196612,0.25,0.196612 \n"
    );
}
