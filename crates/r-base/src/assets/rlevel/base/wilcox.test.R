# GNU's wilcox.test rank-sum core exactly — the W statistic for two samples.
wilcox.test <- function(x, ...) UseMethod("wilcox.test")
wilcox.test.default <- function(x, y = NULL, alternative = c("two.sided", "less", "greater"),
                                mu = 0, paired = FALSE, exact = NULL, correct = TRUE,
                                conf.int = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    if (!is.null(y)) {
        y <- y[is.finite(y)]
        r <- rank(c(x - mu, y))
        n.x <- length(x)
        n.y <- length(y)
        STATISTIC <- sum(r[seq_along(x)]) - n.x * (n.x + 1) / 2
        # normal approximation with continuity correction exactly as GNU
        NTIES <- table(r)
        z <- STATISTIC - n.x * n.y / 2
        SIGMA <- sqrt((n.x * n.y / 12) * ((n.x + n.y + 1) - sum(NTIES^3 - NTIES) / ((n.x + n.y) * (n.x + n.y - 1))))
        CORRECTION <- sign(z) * 0.5
        z <- (z - CORRECTION) / SIGMA
        PVAL <- switch(alternative,
            two.sided = 2 * min(pnorm(z), pnorm(z, lower.tail = FALSE)),
            less = pnorm(z),
            greater = pnorm(z, lower.tail = FALSE))
        structure(list(statistic = structure(STATISTIC, names = "W"),
                       p.value = PVAL,
                       method = "Wilcoxon rank sum test with continuity correction"),
                  class = "htest")
    } else {
        stop("one-sample wilcox.test not yet in this port")
    }
}


