# GNU's binom.test exactly — the minlike two-sided rule and the
# Clopper-Pearson beta-quantile interval.
binom.test <- function(x, n, p = 0.5, alternative = c("two.sided", "less", "greater"),
                       conf.level = 0.95, two.sided.method = c("minlike", "central")) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (length(x) == 2) {
        n <- sum(x)
        x <- x[1]
    }
    PVAL <- switch(alternative,
        less = pbinom(x, n, p),
        greater = pbinom(x - 1, n, p, lower.tail = FALSE),
        two.sided = {
            # minlike exactly: sum of probabilities not exceeding P(X=x)
            d <- dbinom(0:n, n, p)
            dx <- dbinom(x, n, p)
            sum(d[d <= dx * (1 + 1e-7)])
        })
    p.L <- function(x, alpha) if (x == 0) 0 else qbeta(alpha, x, n - x + 1)
    p.U <- function(x, alpha) if (x == n) 1 else qbeta(1 - alpha, x + 1, n - x)
    CINT <- switch(alternative,
        less = c(0, p.U(x, 1 - conf.level)),
        greater = c(p.L(x, 1 - conf.level), 1),
        two.sided = {
            alpha <- (1 - conf.level) / 2
            c(p.L(x, alpha), p.U(x, alpha))
        })
    structure(list(statistic = structure(x, names = "number of successes"),
                   parameter = structure(n, names = "number of trials"),
                   p.value = PVAL,
                   conf.int = structure(CINT, conf.level = conf.level),
                   estimate = structure(x / n, names = "probability of success"),
                   null.value = structure(p, names = "probability of success"),
                   alternative = alternative,
                   method = "Exact binomial test"),
              class = "htest")
}

