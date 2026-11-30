# GNU's t.test one-sample exactly — the mean-over-standard-error lattice.
t.test <- function(x, ...) UseMethod("t.test")
t.test.default <- function(x, y = NULL, alternative = c("two.sided", "less", "greater"),
                           mu = 0, paired = FALSE, var.equal = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    nx <- length(x)
    mx <- mean(x)
    vx <- var(x)
    if (is.null(y)) {
        df <- nx - 1
        stderr <- sqrt(vx / nx)
        STATISTIC <- (mx - mu) / stderr
        PVAL <- switch(alternative,
            two.sided = 2 * pt(-abs(STATISTIC), df),
            less = pt(STATISTIC, df),
            greater = pt(STATISTIC, df, lower.tail = FALSE))
        alpha <- 1 - conf.level
        cint <- switch(alternative,
            two.sided = mx + c(-1, 1) * qt(1 - alpha / 2, df) * stderr,
            less = c(-Inf, mx + qt(conf.level, df) * stderr),
            greater = c(mx - qt(conf.level, df) * stderr, Inf))
        structure(list(statistic = structure(STATISTIC, names = "t"),
                       parameter = structure(df, names = "df"),
                       p.value = PVAL,
                       conf.int = structure(cint, conf.level = conf.level),
                       estimate = structure(mx, names = "mean of x"),
                       null.value = structure(mu, names = "mean"),
                       method = "One Sample t-test"),
                  class = "htest")
    } else {
        stop("two-sample t.test not yet in this port")
    }
}

