# GNU's ks.test one-sample exactly as the deviation lattice arranges.
ks.test <- function(x, y, ..., alternative = c("two.sided", "less", "greater"), exact = NULL) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (is.character(y)) {
        # one-sample: y names the theoretical distribution, dots its parameters
        distfn <- get(y)
        xs <- sort(x[complete.cases(x)])
        n <- length(xs)
        theo <- distfn(xs, ...)
        # D lattice exactly as GNU: both sides of each empirical step
        dp <- (1:n) / n - theo
        dm <- theo - ((1:n) - 1) / n
        D <- switch(alternative,
                    two.sided = max(c(dp, dm)),
                    greater = max(dp),
                    less = max(dm))
        structure(list(statistic = structure(D, names = "D"),
                       method = "One-sample Kolmogorov-Smirnov test"),
                  class = c("ks.test", "htest"))
    } else {
        # two-sample: GNU's cumsum-over-order lattice exactly
        x <- x[complete.cases(x)]
        y <- y[complete.cases(y)]
        n.x <- length(x)
        n.y <- length(y)
        w <- c(x, y)
        z <- cumsum(ifelse(order(w) <= n.x, 1 / n.x, -1 / n.y))
        if (length(unique(w)) < (n.x + n.y)) {
            z <- z[c(which(diff(sort(w)) != 0), n.x + n.y)]
        }
        D <- switch(alternative,
                    two.sided = max(abs(z)),
                    greater = max(z),
                    less = -min(z))
        structure(list(statistic = structure(D, names = "D"),
                       method = "Two-sample Kolmogorov-Smirnov test"),
                  class = c("ks.test", "htest"))
    }
}


