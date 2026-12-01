# GNU's poisson.test exactly — the exact Poisson test exactly as the
# arrangement arranges.
poisson.test <- function(x, T = 1, r = 1, alternative = c("two.sided", "less", "greater"), ...) {
    alternative <- alternative[1]
    mu <- r * T
    if (alternative == "greater") {
        pval <- ppois(x - 1, mu, lower.tail = FALSE)
    } else if (alternative == "less") {
        pval <- ppois(x, mu)
    } else {
        pval <- 2 * min(ppois(x, mu), ppois(x - 1, mu, lower.tail = FALSE))
    }
    est <- x / T
    names(est) <- "event rate"
    structure(list(p.value = pval, estimate = est, parameter = x), class = "htest")
}


