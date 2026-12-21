#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn aov_handles_multistratum_models_and_long_response_names() {
    Session::try_new().expect("initialize session").eval_script(r##"
d <- data.frame(y=1:10,x=1:10,g=gl(2,5))
fit <- aov(y~x, data=d, subset=x>3)
stopifnot(inherits(fit,"aov"),nrow(fit$model)==7L)
fit <- aov(cbind(y,x) ~ 1 + Error(1),data=d)
stopifnot(inherits(fit,"aovlist"),is.matrix(coef(fit)[[1]]),identical(colnames(coef(fit)[[1]]),c("y","x")))
s <- attr(terms(y~x+Error(g),specials=c("offset","Error")),"specials")
stopifnot(identical(s,pairlist(offset=NULL,Error=3L)))
mkAov <- function(nms, n = 50) {
    dflong <- as.data.frame(matrix(pi, n, length(nms),
                                   dimnames = list(NULL, nms)))
    forml <- as.formula(paste0("cbind(", paste(nms, collapse = ","), ") ~ 1 + Error(1)"))
    aov(forml, data=dflong)
}
nLng <- paste0("someReallyLongVariableName", 1:20)
cf1 <- coef(fm1 <- mkAov(vnms <- paste0("v", 1:20)))
cfL <- coef(fmL <- mkAov(nLng)); colnames(cfL[[1]]) <- vnms
stopifnot(all.equal(cf1, cfL))
## mkAov(nLng)  failed in R <= 4.0.0
"##).unwrap();
}

#[test]
fn subset_and_na_action_drop_unobserved_levels_before_stratum_qr() {
    let full = Session::try_new().expect("initialize session").eval_full(
        r##"
set.seed(17)
DF <- data.frame(y = c(rnorm(10), rnorm(10, mean = 3), rnorm(10, mean = 6)),
                 x = factor(rep(c("A", "B", "C"), c(10, 10, 10))),
                 sub = factor(rep(1:10, 3)))
junk <- summary(aov(y ~ x + Error(sub/x), data = DF, subset = (x != "C")))
stopifnot(identical(class(junk),"summary.aovlist"),
          identical(names(junk),c("Error: sub","Error: sub:x")),
          identical(junk[[1]][[1]]$Df,9),
          all.equal(junk[[2]][[1]]$Df,c(1,9)))
f <- lm(y ~ sub/x,DF,subset=x != "C")
stopifnot(identical(dim(f$qr$qr),c(20L,20L)),identical(levels(f$model$x),c("A","B")))
DF$y[DF$x=="C"] <- NA
stopifnot(identical(levels(lm(y~x,DF)$model$x),c("A","B")))
"##,
    );
    assert!(full.error.is_none(), "{}", full.output);
    assert_eq!(full.stderr, "");
}

#[test]
fn empty_model_uses_terms_instead_of_deparsed_lines() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
            long <- response ~ firstLongName + secondLongName + thirdLongName +
                fourthLongName + fifthLongName + sixthLongName + seventhLongName
            terms.noTerms <- function(x, ...) terms(~0)
            stopifnot(length(deparse(long[[3L]])) > 1L,
                      identical(is.empty.model(long), FALSE),
                      identical(is.empty.model(terms(long)), FALSE),
                      is.empty.model(y ~ x - x - 1),
                      is.empty.model(structure(list(), class="noTerms")))
            "#,
        )
        .unwrap();
}
