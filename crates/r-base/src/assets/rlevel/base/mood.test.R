# GNU's mood.test exactly — the squared-rank scale statistic with the
# normal approximation, no-ties path.
mood.test <- function(x, ...) UseMethod("mood.test")
mood.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"), ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    y <- y[is.finite(y)]
    m <- length(x)
    n <- length(y)
    N <- m + n
    E <- m * (N^2 - 1) / 12
    v <- (1 / 180) * m * n * (N + 1) * (N + 2) * (N - 2)
    z <- c(x, y)
    if (!anyDuplicated(z)) {
        r <- rank(z)
        T <- sum((r[seq_along(x)] - (N + 1) / 2)^2)
    } else {
        u <- sort(unique(z))
        a <- tabulate(match(x, u), length(u))
        t <- tabulate(match(z, u), length(u))
        pp <- cumsum((seq_along(z) - (N + 1) / 2)^2)
        ct <- cumsum(t)
        v <- v - (m * n) / (180 * N * (N - 1)) *
            sum(t * (t^2 - 1) * (t^2 - 4 + 15 * (N - 2 * ct + t)^2))
        dp <- diff(c(0, pp[ct]))
        T <- sum(a * dp / t)
    }
    zstat <- (T - E) / sqrt(v)
    pp2 <- pnorm(zstat)
    PVAL <- switch(alternative,
        "less" = pp2,
        "greater" = 1 - pp2,
        "two.sided" = 2 * min(pp2, 1 - pp2))
    structure(list(statistic = structure(zstat, names = "Z"),
                   p.value = PVAL,
                   method = "Mood two-sample test of scale"),
              class = "htest")
}

