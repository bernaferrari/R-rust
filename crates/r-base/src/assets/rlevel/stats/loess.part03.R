# GNU's loess.smooth exactly — the loess evaluation over the lattice.
loess.smooth <- function(x, y, span = 2/3, degree = 1, family = "gaussian",
                         evaluation = 50, ...) {
    fit <- loess(y ~ x, span = span, degree = degree, family = family)
    nx <- seq(min(x), max(x), length.out = evaluation)
    list(x = nx, y = predict(fit, nx))
}


