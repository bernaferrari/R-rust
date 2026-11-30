# GNU's ansari.test exactly as the R-level orchestration arranges — the
# exact distribution flows through the pansari primitive port.
ansari.test <- function(x, ...) UseMethod("ansari.test")
ansari.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"),
                                exact = NULL, conf.int = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[complete.cases(x)]
    y <- y[complete.cases(y)]
    m <- length(x)
    n <- length(y)
    N <- m + n
    r <- rank(c(x, y))
    STATISTIC <- sum(pmin(r, N - r + 1)[seq_along(x)])
    TIES <- (length(r) != length(unique(r)))
    if (is.null(exact)) exact <- ((m < 50L) && (n < 50L))
    if (exact && !TIES) {
        PVAL <- switch(alternative,
            two.sided = {
                if (STATISTIC > ((m + 1)^2 %/% 4 + ((m * n) %/% 2) / 2))
                    p <- 1 - pansari(STATISTIC - 1, m, n)
                else
                    p <- pansari(STATISTIC, m, n)
                min(2 * p, 1)
            },
            less = 1 - pansari(STATISTIC - 1, m, n),
            greater = pansari(STATISTIC, m, n))
    } else {
        z <- (STATISTIC - m * (m + n + 1) / 2) / sqrt(m * n * (m + n + 1) / 12)
        PVAL <- switch(alternative,
            two.sided = 2 * min(pnorm(z), pnorm(z, lower.tail = FALSE)),
            less = pnorm(z), greater = pnorm(z, lower.tail = FALSE))
    }
    structure(list(statistic = structure(STATISTIC, names = "AB"),
                   p.value = PVAL,
                   method = "Ansari-Bradley test"),
              class = "htest")
}

