# GNU's poisson.test exactly for one sample — the exact Poisson tail.
poisson.test <- function(x, T = 1, r = 1, alternative = c("two.sided", "less", "greater"), conf.level = 0.95) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    m <- r * T
    PVAL <- switch(alternative,
        less = ppois(x, m),
        greater = ppois(x - 1, m, lower.tail = FALSE),
        two.sided = min(1, 2 * min(ppois(x, m), ppois(x - 1, m, lower.tail = FALSE))))
    ESTIMATE <- x / T
    structure(list(statistic = structure(x, names = "count"),
                   parameter = structure(T, names = "time base"),
                   p.value = PVAL,
                   estimate = structure(ESTIMATE, names = "event rate"),
                   method = "Exact Poisson test"),
              class = "htest")
}

