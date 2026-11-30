# GNU's chisq.test exactly — Pearson's statistic over expected frequencies.
chisq.test <- function(x, y = NULL, correct = TRUE, p = rep(1/length(x), length(x)),
                       rescale.p = FALSE, simulate.p.value = FALSE, B = 2000) {
    if (!is.null(y)) stop("two-way tables not yet supported in this port")
    n <- sum(x)
    if (rescale.p) p <- p / sum(p)
    E <- n * p
    STATISTIC <- sum((x - E)^2 / E)
    df <- length(x) - 1
    PVAL <- pchisq(STATISTIC, df, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   method = "Chi-squared test for given probabilities",
                   observed = x,
                   expected = E),
              class = "htest")
}


