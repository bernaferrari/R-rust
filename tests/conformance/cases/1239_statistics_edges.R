# SMR-01 through SMR-28. Numeric fields use the same precision on all targets.
probe <- function(id, value) {
    cat(id, "\n", sep="")
    tryCatch(withCallingHandlers({
        x <- value
        if (is.numeric(x)) x <- sprintf("%.12g", x)
        cat(paste(x, collapse="|"), "\n", sep="")
    }, warning=function(w) {
        cat("warning ", conditionMessage(w), "\n", sep="")
        invokeRestart("muffleWarning")
    }), error=function(e) cat("error ",conditionMessage(e),"\n",sep=""))
}
set.seed(2107)
probe("01", { k <- kmeans(iris[,1:4], 3); c(sum(k$size),dim(k$centers),sort(k$size)) })
probe("02", c(shapiro.test(c(rep(0,9),1))$p.value, shapiro.test(1:10)$p.value, shapiro.test(c(0,0,1))$p.value))
probe("03", { y <- cmdscale(dist(USArrests)); c(dim(y),sum(y*y)) })
for (kind in c("Wichmann-Hill","Marsaglia-Multicarry","Super-Duper","Mersenne-Twister",
               "Knuth-TAOCP","Knuth-TAOCP-2002","L'Ecuyer-CMRG","user-supplied")) {
    probe(paste("04",kind), { suppressWarnings(RNGkind(kind));set.seed(123); c(length(.Random.seed),runif(3)) })
}
RNGkind("Mersenne-Twister","Inversion")
x <- c(0.04,0.09,0.11,0.18,0.21,0.36,0.51,0.64,0.83)
probe("05", c(ks.test(x,"punif",exact=TRUE)$p.value, ks.test(x,"punif",exact=FALSE)$p.value))
x <- 1:8
y <- c(1,3,2,6,8,4,7,5)
for (m in c("pearson","spearman","kendall")) probe(paste("06",m), cor.test(x,y,method=m)$p.value)
probe("07", ansari.test(c(1,2,2,4,5), c(1,1,3,6,8))$p.value)
probe("08", { t0 <- t.test(1:7,c(1,3,6,7,9)); c(t0$statistic,t0$parameter,t0$p.value) })
# SMR-09 requires the PORT solver. Its bounds and controls are tracked in ckbed.23.
probe("10-short", decompose(ts(1:7,frequency=4))$figure)
probe("10-single", HoltWinters(lh,alpha=.3,beta=FALSE,gamma=FALSE)$SSE)
probe("10", HoltWinters(lh)$alpha)
probe("11", oneway.test(len ~ dose, data=ToothGrowth)$p.value)
for (kind in c("Buggy Kinderman-Ramage","Ahrens-Dieter","Box-Muller","Inversion","Kinderman-Ramage","user-supplied")) {
    probe(paste("12",kind), { suppressWarnings(RNGkind(normal.kind=kind)); set.seed(123); rnorm(3) })
}
RNGkind("Mersenne-Twister","Inversion")
probe("13", c(is.nan(dlnorm(NA)),is.nan(plnorm(NA)),is.nan(qlnorm(NA))))
probe("14", c(dlogis(-Inf), dlogis(-1e300),dlogis(-Inf,log=TRUE)))
probe("15-d", dlogis(1,scale=0))
probe("15-p", plogis(1,scale=0))
probe("16", { g <- glm(c(0,0,0,1,1,1) ~ c(1,2,3,4,5,6),family=binomial(),control=glm.control(maxit=3)); c(g$converged,g$iter,g$coef) })
probe("17", qtukey(c(1e-10,1e-8,1e-5),4,21))
probe("18", ptukey(1e-10,1,1))
x <- c(99,2,1,4,6,2,0,4,8)
for (m in c("median","keep","constant")) probe(paste("19",m),runmed(x,5,endrule=m))
set.seed(2107)
probe("20", chisq.test(matrix(c(5,2,1,4,8,3),nrow=2),simulate.p.value=TRUE,B=99)$p.value)
probe("21", { x <- c(1,2,NA,4,5); y <- c(2,4,5,6,9); z <- resid(lm(y~x, na.action=na.exclude)); c(length(z),which(is.na(z)),z[1]) })
samples <- list(c(1,2,3,4),c(5,7,9,10),c(2,4,6,11))
probe("22-kruskal", kruskal.test(samples)$p.value)
probe("22-bartlett", bartlett.test(samples)$p.value)
probe("22-fligner", fligner.test(samples)$p.value)
probe("23-optional", complete.cases(NULL, c(NA, 1), NULL))
probe("23-no-input", complete.cases(NULL, NULL))
probe("23-none", complete.cases())
probe("23", ls.diag(lsfit(1:8,y=c(2,3,2,6,7,8,9,8)))$std.err)
x <- matrix(1:9,3)+diag(3)
probe("24", c(kappa(x),kappa(x,exact=TRUE)))
probe("25", { z <- determinant(x); c(z$sign,as.numeric(z$modulus)) })
set.seed(2107)
probe("26", rcauchy(5))
# The ML iteration ends at slightly different coefficients in the pinned
# arm64 macOS and x86_64 Linux builds. Check complete triples at 12 digits,
# keeping the paired changes together rather than rounding all our probes.
probe("27", {
    x <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1)
    fit <- arima(x,c(1,0,1),method="ML")
    triple <- paste(sprintf("%.12g", fit$coef), collapse="|")
    stopifnot(fit$code == 0L, triple %in% c(
        "0.798338647141|-0.307345195455|2.54626792251",
        "0.798338647141|-0.307345195454|2.5462679225"))
    sprintf("%.9g", fit$coef)
})
probe("28", { z <- seq(-5,5,length.out=121);c(sum(dnorm(z)),sum(dt(z,5)),sum(dlogis(z))) })
