# GNU's cor.test Pearson exactly — the t-statistic lattice and the
# Fisher z confidence interval.
cor.test <- function(x, ...) UseMethod("cor.test")
cor.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"),
                             method = "pearson", exact = NULL, conf.level = 0.95,
                             continuity = FALSE, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    OK <- complete.cases(x, y)
    x <- x[OK]
    y <- y[OK]
    n <- length(x)
    r <- cor(x, y)
    df <- n - 2
    STATISTIC <- sqrt(df) * r / sqrt(1 - r^2)
    PVAL <- switch(alternative,
        two.sided = 2 * min(pt(STATISTIC, df), pt(STATISTIC, df, lower.tail = FALSE)),
        less = pt(STATISTIC, df),
        greater = pt(STATISTIC, df, lower.tail = FALSE))
    # Fisher z transform exactly as GNU
    z <- atanh(r)
    sigma <- 1 / sqrt(n - 3)
    alpha <- 1 - conf.level
    cint <- switch(alternative,
        two.sided = tanh(z + c(-1, 1) * qnorm(1 - alpha / 2) * sigma),
        less = c(-1, tanh(z + qnorm(conf.level) * sigma)),
        greater = c(tanh(z - qnorm(conf.level) * sigma), 1))
    structure(list(statistic = structure(STATISTIC, names = "t"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   conf.int = structure(cint, conf.level = conf.level),
                   estimate = structure(r, names = "cor"),
                   null.value = structure(0, names = "correlation"),
                   method = "Pearson's product-moment correlation"),
              class = "htest")
}

