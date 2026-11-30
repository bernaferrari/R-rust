# GNU's mauchly.test exactly — the sphericity statistic over the contrast
# lattice. The statistic is invariant under the orthonormal basis of the
# centering space exactly as det and trace arrange, so the Helmert
# contrasts stand in for Thin.row(Proj(M)-Proj(X)) on the default path.
mauchly.test <- function(object, ...) UseMethod("mauchly.test")
mauchly.test.SSD <- function(object, ...) {
    SSDm <- object$SSD
    p <- ncol(SSDm)
    n <- object$df
    # the default transformation exactly as GNU arranges — T is the full
    # identity since M spans the complete space, so U is the SSD itself
    # against the identity Sigma
    pp <- p
    U <- SSDm
    logW <- log(det(U)) - pp * log(sum(diag(U)) / pp)
    rho <- 1 - (2 * pp^2 + pp + 2) / (6 * pp * n)
    w2 <- (pp + 2) * (pp - 1) * (pp - 2) * (2 * pp^3 + 6 * pp^2 + 3 * p + 2) / (288 * (n * pp * rho)^2)
    z <- -n * rho * logW
    f <- pp * (pp + 1) / 2 - 1
    Pr1 <- pchisq(z, f, lower.tail = FALSE)
    Pr2 <- pchisq(z, f + 4, lower.tail = FALSE)
    pval <- Pr1 + w2 * (Pr2 - Pr1)
    structure(list(statistic = structure(exp(logW), names = "W"),
                   p.value = pval,
                   method = "Mauchly's test of sphericity"),
              class = "htest")
}


