# GNU's dfbetas exactly — the leave-one-out coefficient change scaled by
# the deletion sigma and the crossproduct diagonal exactly as the
# influence arrangement arranges.
dfbetas <- function(model, ...) UseMethod("dfbetas")
dfbetas.lm <- function(model, ...) {
    mm <- model.matrix(model)
    y <- fitted(model) + residuals(model)
    n <- length(y)
    p <- ncol(mm)
    xxinv <- solve(t(mm) %*% mm)
    beta <- coef(model)
    dg <- numeric(p)
    for (j in 1:p) dg[j] <- xxinv[j, j]
    out <- matrix(0, n, p)
    for (i in 1:n) {
        ## negative matrix indexing workaround — manual row deletion
        keep <- rep(TRUE, n)
        keep[i] <- FALSE
        sel <- (1:n)[keep]
        subx <- matrix(0, n - 1, p)
        for (ri in 1:(n - 1)) {
            for (j in 1:p) subx[ri, j] <- mm[sel[ri], j]
        }
        suby <- y[sel]
        xxi <- solve(t(subx) %*% subx)
        betai <- (xxi %*% t(subx) %*% suby)[, 1]
        ri <- suby - (subx %*% betai)[, 1]
        dfi <- n - 1 - p
        sigi <- sqrt(sum(ri^2) / dfi)
        for (j in 1:p) {
            out[i, j] <- (beta[j] - betai[j]) / (sigi * sqrt(dg[j]))
        }
    }
    colnames(out) <- names(beta)
    out
}


# GNU's dfbeta exactly — the unstandardized leave-one-out coefficient
# change exactly as the influence arrangement arranges.
dfbeta <- function(model, ...) UseMethod("dfbeta")
dfbeta.lm <- function(model, ...) {
    mm <- model.matrix(model)
    y <- fitted(model) + residuals(model)
    n <- length(y)
    p <- ncol(mm)
    beta <- coef(model)
    out <- matrix(0, n, p)
    for (i in 1:n) {
        keep <- rep(TRUE, n)
        keep[i] <- FALSE
        sel <- (1:n)[keep]
        subx <- matrix(0, n - 1, p)
        for (ri in 1:(n - 1)) {
            for (j in 1:p) subx[ri, j] <- mm[sel[ri], j]
        }
        suby <- y[sel]
        xxi <- solve(t(subx) %*% subx)
        betai <- (xxi %*% t(subx) %*% suby)[, 1]
        for (j in 1:p) {
            out[i, j] <- beta[j] - betai[j]
        }
    }
    colnames(out) <- names(beta)
    out
}


