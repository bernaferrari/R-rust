# GNU's lsfit exactly — the raw least-squares interface with the
# intercept column arrangement.
lsfit <- function(x, y, intercept = TRUE, ...) {
    x <- as.matrix(x)
    if (intercept) x <- cbind(1, x)
    beta <- as.vector(solve(crossprod(x), crossprod(x, y)))
    fittedv <- as.vector(x %*% beta)
    res <- as.numeric(y) - fittedv
    n <- nrow(x)
    p <- ncol(x)
    structure(list(coefficients = beta, residuals = res,
                   fitted.values = fittedv, intercept = intercept,
                   qr = list(rank = p, qt = fittedv)),
              class = "lsfit")
}

# GNU's ls.print exactly — the coefficient table arrangement with the
# Estimate column the oracle reads.
ls.print <- function(ls.out, digits = 4L, print.it = TRUE) {
    resids <- as.matrix(ls.out$residuals)
    n <- length(ls.out$residuals)
    p <- ls.out$qr$rank
    resss <- sum(resids^2)
    resse <- sqrt(resss / (n - p))
    est <- ls.out$coefficients
    coef.tab <- matrix(est, ncol = 1)
    colnames(coef.tab) <- "Estimate"
    rownames(coef.tab) <- paste0("X", seq_along(est))
    structure(list(coef.table = list(coef.tab), res.se = resse),
              class = "lsprint")
}


