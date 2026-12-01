# GNU's mantelhaen.test exactly for 2x2xK arrays — the Cochran-Mantel-Haenszel
# DELTA lattice with the four-margin hypergeometric variance, the Yates
# correction folding at |DELTA| >= .5, and the common odds ratio estimate.
mantelhaen.test <- function(x, correct = TRUE, alternative = c("two.sided", "less", "greater"), exact = FALSE) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    dm <- dim(x)
    if (length(dm) != 3 || dm[1] != 2 || dm[2] != 2) stop("only 2x2xK arrays in this port")
    K <- dm[3]
    DELTA <- 0
    vsum <- 0
    s.diag <- 0
    s.offd <- 0
    for (k in 1:K) {
        off <- (k - 1) * 4
        a <- x[1 + off]
        b <- x[2 + off]
        cc <- x[3 + off]
        d <- x[4 + off]
        n <- a + b + cc + d
        sx1 <- a + cc
        sx2 <- b + d
        sy1 <- a + b
        sy2 <- cc + d
        DELTA <- DELTA + (a - sx1 * sy1 / n)
        vsum <- vsum + sx1 * sx2 * sy1 * sy2 / (n^2 * (n - 1))
        s.diag <- s.diag + a * d / n
        s.offd <- s.offd + cc * b / n
    }
    YATES <- if (correct && abs(DELTA) >= 0.5) 0.5 else 0
    STATISTIC <- (abs(DELTA) - YATES)^2 / vsum
    PARAMETER <- 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    METHOD <- paste("Mantel-Haenszel chi-squared test",
                    if (YATES) "with" else "without",
                    "continuity correction")
    ESTIMATE <- s.diag / s.offd
    structure(list(statistic = structure(STATISTIC, names = "Mantel-Haenszel X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   estimate = structure(ESTIMATE, names = "common odds ratio"),
                   method = METHOD),
              class = "htest")
}


