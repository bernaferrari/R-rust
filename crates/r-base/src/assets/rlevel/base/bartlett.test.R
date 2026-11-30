# GNU's bartlett.test exactly — the corrected chi-squared over group variances.
bartlett.test <- function(x, ...) UseMethod("bartlett.test")
bartlett.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- g[OK]
    k <- length(unique(g))
    n <- length(x)
    vars <- tapply(x, g, var)
    ns <- tapply(x, g, length)
    v <- as.numeric(vars)
    ni <- as.numeric(ns)
    # pooled variance and the correction exactly as GNU
    sp <- sum((ni - 1) * v) / (n - k)
    STATISTIC <- ((n - k) * log(sp) - sum((ni - 1) * log(v)))
    correction <- 1 + (sum(1 / (ni - 1)) - 1 / (n - k)) / (3 * (k - 1))
    STATISTIC <- STATISTIC / correction
    df <- k - 1
    PVAL <- pchisq(STATISTIC, df, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Bartlett's K-squared"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   method = "Bartlett test of homogeneity of variances"),
              class = "htest")
}

