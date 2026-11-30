# GNU's friedman.test exactly — within-block ranks and the tie-corrected
# chi-squared over column sums.
friedman.test <- function(x, ...) UseMethod("friedman.test")
friedman.test.default <- function(x, ...) {
    k <- ncol(x)
    n <- nrow(x)
    # rank within each row exactly as apply(y, 1, rank)
    r <- matrix(0, n, k)
    for (i in 1:n) {
        r[i, ] <- rank(x[i, ])
    }
    # tie correction per row exactly as tapply(c(r), row(r), table)
    tie.sum <- 0
    for (i in 1:n) {
        tt <- table(r[i, ])
        for (u in tt) tie.sum <- tie.sum + u^3 - u
    }
    colsums <- colSums(r)
    STATISTIC <- 12 * sum((colsums - n * (k + 1) / 2)^2) /
        (n * k * (k + 1) - tie.sum / (k - 1))
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Friedman chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Friedman rank sum test"),
              class = "htest")
}


