# GNU's quade.test exactly — the range-weighted within-block ranks lattice.
quade.test <- function(x, ...) UseMethod("quade.test")
quade.test.default <- function(x, ...) {
    k <- ncol(x)
    b <- nrow(x)
    r <- matrix(0, b, k)
    for (i in 1:b) r[i, ] <- rank(x[i, ])
    q <- numeric(b)
    for (i in 1:b) q[i] <- max(x[i, ]) - min(x[i, ])
    q <- rank(q)
    s <- matrix(0, b, k)
    for (i in 1:b) s[i, ] <- q[i] * (r[i, ] - (k + 1) / 2)
    A <- sum(s^2)
    B <- sum(colSums(s)^2) / b
    if (A == B) {
        STATISTIC <- NaN
        PARAMETER <- c(NA_real_, NA_real_)
        PVAL <- gamma(k + 1)^(1 - b)
    } else {
        STATISTIC <- (b - 1) * B / (A - B)
        PARAMETER <- c(k - 1, (b - 1) * (k - 1))
        PVAL <- pf(STATISTIC, PARAMETER[1], PARAMETER[2], lower.tail = FALSE)
    }
    structure(list(statistic = structure(STATISTIC, names = "Quade F"),
                   parameter = structure(PARAMETER, names = c("num df", "denom df")),
                   p.value = PVAL,
                   method = "Quade test"),
              class = "htest")
}

