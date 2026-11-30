# GNU's fligner.test exactly — the median-centered qnorm scores lattice.
fligner.test <- function(x, ...) UseMethod("fligner.test")
fligner.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- factor(g[OK])
    k <- length(unique(g))
    n <- length(x)
    x <- x - tapply(x, g, median)[g]
    a <- qnorm((1 + rank(abs(x)) / (n + 1)) / 2)
    a <- a - mean(a)
    v <- sum(a^2) / (n - 1)
    grp.means <- tapply(a, g, mean)
    grp.lens <- tapply(a, g, length)
    STATISTIC <- sum(grp.lens * grp.means^2) / v
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Fligner-Killeen:med chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Fligner-Killeen test of homogeneity of variances"),
              class = "htest")
}

