# Seeded base/stats differential cases. Singular vectors may change sign,
# but their projections, reconstruction, names and singular values must agree.
line <- function(...) cat(paste(c(...), collapse = " "), "\n", sep = "")
nums <- function(...) line(sprintf("%.10g", c(...)))
set.seed(2107)
x <- matrix(rnorm(18), 6, 3, dimnames = list(letters[1:6], LETTERS[1:3]))
p <- prcomp(x)
line(names(p), rownames(p$x), colnames(p$x), rownames(p$rotation), colnames(p$rotation))
nums(p$sdev)
centered <- sweep(x, 2, p$center)
stopifnot(isTRUE(all.equal(p$x, centered %*% p$rotation, tolerance = 1e-12)),
          isTRUE(all.equal(p$x %*% t(p$rotation), centered, tolerance = 1e-12)))
for (raw in c(FALSE, TRUE)) {
    nm <- colnames(poly(1:8, 3, raw = raw))
    line(typeof(nm), nm)
}
for (ties in list(mean, min, "ordered", list("ordered", mean), sum))
    nums(approx(c(1, 1, 2, 3, 3), c(4, 2, 4, 8, 7), seq(1, 3, .5), ties = ties)$y)

report_warning <- function(w) {
    line(conditionMessage(w))
    invokeRestart("muffleWarning")
}
x <- 1:10
y <- as.integer(x > 5)
fit <- withCallingHandlers(glm(y ~ x, family = binomial(), control = glm.control(maxit = 3)),
                           warning = report_warning)
line(as.character(fit$converged), fit$iter)
nums(fitted(fit))
at <- withCallingHandlers(ansari.test(c(1, 4, 6, 7), 6:10), warning = report_warning)
nums(at$statistic, at$p.value)
ks <- ks.test(c(.03, .12, .25, .6, .95), "punif", exact = TRUE)
nums(ks$statistic, ks$p.value)

set.seed(2107)
x <- matrix(rnorm(16), 4, 4)
s <- crossprod(x)
roots <- polyroot(c(1, 2, 3))
roots <- roots[order(Im(roots))]
nums(Re(roots), Im(roots), det(s), chol(s), eigen(s)$values, svd(s)$d,
     integrate(sin, 0, pi)$value, t.test(x)$p.value)

for (n in c(4L, 11L, 12L, 30L)) {
    sw <- shapiro.test(seq_len(n))
    nums(sw$statistic, sw$p.value)
}
for (alternative in c("less", "greater", "two.sided")) {
    pt <- poisson.test(c(3, 7), c(1, 3), r = 2, alternative = alternative)
    nums(pt$estimate, pt$p.value, pt$conf.int)
}
nums(poisson.test(c(3, 7), c(1, 3), r = 2, two.sided.method = "central")$p.value)
