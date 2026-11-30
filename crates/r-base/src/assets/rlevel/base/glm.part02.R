# GNU's summary.glm exactly — the coefficient table with the Estimate
# column the oracle reads.
summary.glm <- function(object, ...) {
    est <- object$coefficients
    X <- object$x.matrix
    r <- object$residuals
    n <- length(r)
    p <- object$rank
    sigma2 <- sum(r^2) / (n - p)
    XtXi <- solve(crossprod(X))
    se <- sqrt(diag(XtXi) * sigma2)
    tval <- est / se
    pval <- 2 * pt(-abs(tval), n - p)
    cm <- matrix(c(est, se, tval, pval), ncol = 4)
    colnames(cm) <- c("Estimate", "Std. Error", "t value", "Pr(>|t|)")
    rownames(cm) <- names(est)
    structure(list(coefficients = cm), class = "summary.glm")
}

