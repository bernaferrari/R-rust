#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn stratified_effects_means_and_contrasts_use_the_fitted_design() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
N <- c(0,1,0,1,1,1,0,0,0,1,1,0,1,1,0,0,1,0,1,0,1,1,0,0)
P <- c(1,1,0,0,0,1,0,1,1,1,0,0,0,1,0,1,1,0,0,1,0,1,1,0)
K <- c(1,0,0,1,0,1,1,0,0,1,0,1,0,1,1,0,0,0,1,1,1,0,1,0)
yield <- c(49.5,62.8,46.8,57.0,59.8,58.5,55.5,56.0,62.8,55.8,69.5,55.0,
           62.0,48.8,45.5,44.2,52.0,51.5,49.8,48.8,57.2,59.0,53.2,56.0)
npk <- data.frame(`block no`=gl(6,4), N=factor(N), P=factor(P),
                  K=factor(K), yield=yield, check.names=FALSE)
op <- options(contrasts=c("contr.helmert", "contr.treatment"))
fit <- aov(yield ~ N*P*K + Error(`block no`), npk)
effects <- model.tables(fit)
means <- model.tables(fit, "means")
stopifnot(identical(names(effects$tables), c("N","P","K","N:P","N:K","P:K","N:P:K")),
          identical(unname(effects$n), c(12L,12L,12L,6L,6L,6L,3L)),
          identical(round(as.numeric(effects$tables$N), 4), c(-2.8083, 2.8083)),
          identical(round(as.numeric(means$tables[["Grand mean"]]), 9), 54.875),
          identical(dim(means$tables[["N:P:K"]]), c(2L,2L,2L)),
          identical(attr(means$tables[["N:P:K"]],"strata"), c("N:P:K"="block no")),
          identical(colnames(proj(fit)$Within), c("N","P","K","N:P","N:K","P:K","Residuals")),
          identical(as.numeric(eff.aovlist(fit)[,"N:P:K"]), c(1,0)),
          identical(round(se.contrast(fit, list(N=="0", N=="1"), data=npk), 7), 1.6041901))
"#,
        )
        .unwrap();
}

#[test]
fn projection_columns_and_contrasts_follow_the_model_terms() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(7, 1, 3, 6, 10, 13)
g <- gl(2L, 3L)
y <- c(6, 2, 9, 4, 1, 7)
fit <- lm(y ~ g+x)
z <- proj(fit)
stopifnot(identical(colnames(z), c("(Intercept)", "g", "x", "Residuals")),
          isTRUE(all.equal(as.numeric(rowSums(z)), y)),
          identical(unname(attr(z, "df")), c(1,1,1,3)))
a <- aov(y ~ g)
means <- model.tables(a, "means")
stopifnot(identical(names(means$tables), c("Grand mean","g")),
          identical(round(as.numeric(means$tables$g),4), c(5.6667,4)),
          identical(tryCatch(se.contrast(a, list(g==1, g==2),coef=c(1,1)), error=conditionMessage),
                    "'coef' must define a contrast, i.e., sum to 0"))
"#,
        )
        .unwrap();
}
