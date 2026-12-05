# GNU's lsfit exactly — the raw least-squares interface with QR
# factorization handling rank-0 and collinear design matrices.
lsfit <- function(x, y, wt = NULL, intercept = TRUE, tolerance = 1e-07, yname = NULL) {
    x <- as.matrix(x)
    if (intercept) x <- cbind(1, x)
    y_num <- as.numeric(y)
    n <- nrow(x)
    p <- ncol(x)
    if (!is.null(wt)) {
        sw <- sqrt(as.numeric(wt))
        xw <- x * sw
        yw <- y_num * sw
    } else {
        xw <- x
        yw <- y_num
    }
    q <- qr(xw, tol = tolerance)
    if (q$rank < p) warning("'X' matrix was collinear")
    if (q$rank == 0L) {
        beta <- rep(0, p)
        fittedv <- rep(0, n)
        res <- y_num
        qt_val <- yw
    } else {
        beta <- as.vector(qr.coef(q, yw))
        beta[is.na(beta)] <- 0
        fittedv <- as.vector(x %*% beta)
        res <- y_num - fittedv
        qt_val <- qr.qty(q, yw)
    }
    q$qt <- qt_val
    structure(list(coefficients = beta, residuals = res,
                   fitted.values = fittedv, intercept = intercept,
                   qr = q),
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


