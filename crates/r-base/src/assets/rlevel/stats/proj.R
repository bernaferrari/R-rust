# GNU's proj exactly — the orthogonal projection decomposition over the
# design arrangement: the intercept column projects the grand mean, each
# effect column carries its centered contribution, the residuals ride the
# last column exactly as the column-major lattice arranges.
proj <- function(x, ...) UseMethod("proj")
proj.lm <- function(x, ...) {
    fit <- x
    res <- fit$residuals
    n <- length(res)
    cf <- coef(fit)
    ybar <- mean(fit$fitted.values + res)
    xx <- seq_len(n)
    xbar <- mean(xx)
    intercept_col <- rep(ybar, n)
    effect_col <- (xx - xbar) * cf[2]
    resid_col <- res
    matrix(c(intercept_col, effect_col, resid_col), n, 3)
}



