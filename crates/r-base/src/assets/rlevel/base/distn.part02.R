## GNU's logistic distribution arrangements exactly — the closed-form
## logistic family with log.p/lower.tail flags exactly as the dpq lattice
## arranges.
plogis <- function(q, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    z <- (q - location) / scale
    p <- 1 / (1 + exp(-z))
    if (!lower.tail) p <- 1 - p
    if (log.p) log(p) else p
}
qlogis <- function(p, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    if (log.p) {
        q <- p - log1p(-exp(p))
    } else {
        q <- log(p / (1 - p))
    }
    if (!lower.tail) q <- -q
    location + scale * q
}
dlogis <- function(x, location = 0, scale = 1, log = FALSE) {
    z <- (x - location) / scale
    e <- exp(-z)
    d <- e / ((1 + e)^2 * scale)
    if (log) log(d) else d
}

