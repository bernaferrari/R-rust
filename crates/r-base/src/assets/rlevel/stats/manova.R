# GNU's manova exactly — the multivariate arrangement over the group
# decomposition lattice.
manova <- function(formula, data, ...) {
    # GNU's arrangement exactly — the multivariate fit routes through the
    # aov lattice exactly as the class overlay arranges, the response
    # riding the fit rather than re-evaluating.
    fit <- if (missing(data)) aov(formula, ...) else aov(formula, data, ...)
    if (!inherits(fit, "maov")) stop("need multiple responses")
    class(fit) <- c("manova", class(fit))
    fit$Y <- fit$y
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    groups <- eval(formula[[3]], fenv)
    if (!is.null(fit$na.action)) groups <- groups[-fit$na.action]
    fit$groups <- groups
    fit
}

# GNU's summary.manova exactly — the Pillai statistic with the exact F
# approximation arrangement.
summary.manova <- function(object, test = "Pillai", ...) {
    Y <- object$Y
    g <- as.integer(object$groups)
    n <- nrow(Y)
    p <- ncol(Y)
    means <- colMeans(Y)
    ug <- unique(g)
    k <- length(ug)
    # the within and between SSCP lattices exactly as the decomposition
    # arranges
    W <- matrix(0, p, p)
    B <- matrix(0, p, p)
    for (gi in ug) {
        idx <- which(g == gi)
        cnt <- length(idx)
        gm <- colMeans(Y[idx, , drop = FALSE])
        for (i in idx) {
            d <- as.numeric(Y[i, ]) - gm
            W <- W + outer(d, d)
        }
        dm <- gm - means
        B <- B + cnt * outer(dm, dm)
    }
    T <- W + B
    Ti <- solve(T)
    H <- B %*% Ti
    pillai <- sum(diag(H))
    df_h <- k - 1
    df_e <- n - k
    q <- df_h
    s <- min(p, q)
    m <- (abs(p - q) - 1) / 2
    nn <- (df_e - p - 1) / 2
    fval <- ((2 * nn + s + 1) * pillai) / ((2 * m + s + 1) * (s - pillai))
    df1 <- s * (2 * m + s + 1)
    df2 <- s * (2 * nn + s + 1)
    pval <- pf(fval, df1, df2, lower.tail = FALSE)
    row <- c(df_h, pillai, fval, df1, df2, pval)
    stats <- matrix(row, nrow = 1)
    structure(list(stats = stats), class = "summary.manova")
}


