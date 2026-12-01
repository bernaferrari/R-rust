# GNU's mcnemar.test exactly — the upper-triangular discordance lattice.
mcnemar.test <- function(x, y = NULL, correct = TRUE) {
    if (!is.null(y)) stop("two-vector form not yet in this port")
    r <- nrow(x)
    PARAMETER <- r * (r - 1) / 2
    METHOD <- "McNemar's Chi-squared test"
    tx <- t(x)
    if (correct && (r == 2) && any(x - tx != 0)) {
        yy <- abs(x - tx) - 1
        METHOD <- paste(METHOD, "with continuity correction")
    } else {
        yy <- x - tx
    }
    xs <- x + tx
    # upper triangle positions exactly as upper.tri arranges
    vals <- c()
    den <- c()
    for (i in 1:r) {
        for (j in 1:r) {
            if (i < j) {
                vals <- c(vals, yy[i + (j - 1) * r])
                den <- c(den, xs[i + (j - 1) * r])
            }
        }
    }
    STATISTIC <- sum(vals^2 / den)
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "McNemar's chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}

