# GNU's .lm.fit minimal exactly as the least-squares solve arranges.
.lm.fit <- function(x, y) {
    cf <- as.numeric(solve(t(x) %*% x) %*% t(x) %*% y)
    structure(list(coefficients = cf), class = "lm")
}

