# GNU's kruskal.test exactly — the rank-sum chi-squared with tie correction.
kruskal.test <- function(x, ...) UseMethod("kruskal.test")
kruskal.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- factor(g[OK])
    k <- length(unique(g))
    n <- length(x)
    r <- rank(x)
    TIES <- table(x)
    STATISTIC <- sum(tapply(r, g, sum)^2 / tapply(r, g, length))
    STATISTIC <- ((12 * STATISTIC / (n * (n + 1)) - 3 * (n + 1)) /
                  (1 - sum(TIES^3 - TIES) / (n^3 - n)))
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Kruskal-Wallis chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Kruskal-Wallis rank sum test"),
              class = "htest")
}

