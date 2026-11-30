# GNU's summary.lm exactly — the aliased lattice riding the fit exactly
# as the coefficient diagnostics arrange.
summary.lm <- function(object, ...) {
    # GNU's summary arrangement exactly — the coefficient matrix carries the
    # estimate, standard error, t value and p value columns, the residual
    # standard error, the r-squared lattice and the F statistic.
    est <- object$coefficients
    aliased <- object$aliased
    res <- object$residuals
    X <- object$x.matrix
    n <- length(object$y)
    keep <- !is.na(est)
    Xk <- X[, keep, drop = FALSE]
    bk <- est[keep]
    p <- sum(keep)
    rdf <- object$df.residual
    rss <- sum(res^2)
    sigma <- sqrt(rss / rdf)
    xtxinv <- solve(crossprod(Xk))
    se <- sqrt(diag(xtxinv) * rss / rdf)
    tval <- bk / se
    pval <- 2 * pt(-abs(tval), rdf)
    cmat <- cbind(bk, se, tval, pval)
    colnames(cmat) <- c("Estimate", "Std. Error", "t value", "Pr(>|t|)")
    rownames(cmat) <- names(bk)
    yv <- object$y
    has_intercept <- any(keep) && colnames(X)[which(keep)[1]] == "(Intercept)" || "(Intercept)" %in% colnames(X)[keep]
    if (has_intercept) {
        tss <- sum((yv - mean(yv))^2)
        dfnum <- p - 1
    } else {
        tss <- sum(yv^2)
        dfnum <- p
    }
    rsq <- 1 - rss / tss
    adjrsq <- 1 - (1 - rsq) * (n - 1) / (n - p)
    fstat <- c((tss - rss) / dfnum / (rss / rdf), dfnum, rdf)
    names(fstat) <- c("value", "numdf", "dendf")
    structure(list(coefficients = cmat, aliased = aliased, residuals = res,
                   sigma = sigma, df = c(p, rdf, p), r.squared = rsq,
                   adj.r.squared = adjrsq, fstatistic = fstat, cov.unscaled = xtxinv),
              class = "summary.lm")
}

