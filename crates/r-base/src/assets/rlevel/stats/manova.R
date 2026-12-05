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
    groups <- tryCatch(eval(formula[[3L]], fenv), error = function(e) NULL)
    if (!is.null(groups) && !is.null(fit$na.action)) groups <- groups[-fit$na.action]
    fit$groups <- groups
    fit
}

.manova_Pillai <- function(eig, q, df.res) {
    test <- sum(eig / (1 + eig))
    p <- length(eig)
    s <- min(p, q)
    n <- 0.5 * (df.res - p - 1)
    m <- 0.5 * (abs(p - q) - 1)
    tmp1 <- 2 * m + s + 1
    tmp2 <- 2 * n + s + 1
    c(test, (tmp2 / tmp1 * test) / (s - test), s * tmp1, s * tmp2)
}

.manova_Wilks <- function(eig, q, df.res) {
    test <- prod(1 / (1 + eig))
    p <- length(eig)
    tmp1 <- df.res - 0.5 * (p - q + 1)
    tmp2 <- (p * q - 2) / 4
    tmp3 <- p^2 + q^2 - 5
    tmp3 <- if (tmp3 > 0) sqrt(((p * q)^2 - 4) / tmp3) else 1
    c(test, ((test^(-1 / tmp3) - 1) * (tmp1 * tmp3 - 2 * tmp2)) / p / q,
      p * q, tmp1 * tmp3 - 2 * tmp2)
}

.manova_HL <- function(eig, q, df.res) {
    test <- sum(eig)
    p <- length(eig)
    m <- 0.5 * (abs(p - q) - 1)
    n <- 0.5 * (df.res - p - 1)
    s <- min(p, q)
    tmp1 <- 2 * m + s + 1
    tmp2 <- 2 * (s * n + 1)
    c(test, (tmp2 * test) / s / s / tmp1, s * tmp1, tmp2)
}

.manova_Roy <- function(eig, q, df.res) {
    p <- length(eig)
    test <- max(eig)
    tmp1 <- max(p, q)
    tmp2 <- df.res - tmp1 + q
    c(test, (tmp2 * test) / tmp1, tmp1, tmp2)
}

# GNU's summary.manova exactly — Pillai / Wilks / Hotelling-Lawley / Roy
# over the maov effects and residual SSCP matrices, supporting intercept-only
# models and intercept = TRUE.
summary.manova <- function(object,
                           test = c("Pillai", "Wilks", "Hotelling-Lawley", "Roy"),
                           intercept = FALSE, tol = 1e-07, ...) {
    if (!inherits(object, "maov"))
        stop("object must be of class 'manova' or 'maov'")
    test <- match.arg(test)
    asgn <- object$assign[object$qr$pivot[seq_len(object$rank)]]
    uasgn <- unique(asgn)
    nterms <- length(uasgn)
    effects <- object$effects
    if (!is.null(effects))
        effects <- as.matrix(effects)[seq_along(asgn), , drop = FALSE]
    rdf <- object$df.residual
    nmeffect <- c("(Intercept)", attr(object$terms, "term.labels"))
    resid <- as.matrix(object$residuals)
    wt <- object$weights
    if (!is.null(wt))
        resid <- resid * sqrt(wt)
    nresp <- NCOL(resid)
    if (nresp <= 1L)
        stop("need multiple responses")
    if (is.null(effects)) {
        df <- nterms <- 0
        ss <- list(0)
        nmrows <- character()
    } else {
        df <- numeric(nterms)
        ss <- vector("list", nterms)
        nmrows <- character(nterms)
        for (i in seq_len(nterms)) {
            ai <- (asgn == uasgn[i])
            nmrows[i] <- nmeffect[1L + uasgn[i]]
            df[i] <- sum(ai)
            ss[[i]] <- crossprod(effects[ai, , drop = FALSE])
        }
    }
    pm <- pmatch("(Intercept)", nmrows, 0L)
    if (!intercept && pm > 0L) {
        nterms <- nterms - 1L
        df <- df[-pm]
        nmrows <- nmrows[-pm]
        ss <- ss[-pm]
    }
    names(ss) <- nmrows
    nt <- nterms
    if (rdf > 0) {
        nt <- nterms + 1L
        df[nt] <- rdf
        ss[[nt]] <- crossprod(resid)
        names(ss)[nt] <- nmrows[nt] <- "Residuals"
        ok <- df[-nt] > 0
        eigs <- array(NA, c(nterms, nresp), dimnames = list(nmrows[-nt], NULL))
        stats <- matrix(NA, nt, 5L,
                        dimnames = list(nmrows, c(test, "approx F", "num Df", "den Df", "Pr(>F)")))
        sc <- sqrt(sss <- diag(ss[[nt]]))
        for (i in seq_len(nterms)[ok]) sss <- sss + diag(ss[[i]])
        sc[sc < sqrt(sss) * 1e-06] <- 1
        D <- diag(1 / sc)
        rss.qr <- qr(D %*% ss[[nt]] %*% D, tol = tol)
        if (rss.qr$rank < ncol(resid))
            stop(sprintf("residuals have rank %d < %d", rss.qr$rank, ncol(resid)))
        for (i in seq_len(nterms)[ok]) {
            A1 <- qr.coef(rss.qr, D %*% ss[[i]] %*% D)
            eigs[i, ] <- Re(eigen(A1, symmetric = FALSE, only.values = TRUE)$values)
            stats[i, 1L:4L] <- switch(test,
                Pillai = .manova_Pillai(eigs[i, ], df[i], df[nt]),
                Wilks = .manova_Wilks(eigs[i, ], df[i], df[nt]),
                `Hotelling-Lawley` = .manova_HL(eigs[i, ], df[i], df[nt]),
                Roy = .manova_Roy(eigs[i, ], df[i], df[nt]))
            ok2 <- stats[, 2L] >= 0 & stats[, 3L] > 0 & stats[, 4L] > 0
            ok2 <- !is.na(ok2) & ok2
            stats[ok2, 5L] <- pf(stats[ok2, 2L], stats[ok2, 3L], stats[ok2, 4L], lower.tail = FALSE)
        }
        x <- list(row.names = nmrows, SS = ss, Eigenvalues = eigs,
                  stats = cbind(Df = df, stats = stats))
    } else {
        x <- list(row.names = nmrows, SS = ss, Df = df)
    }
    class(x) <- "summary.manova"
    x
}

print.summary.manova <- function(x, digits = getOption("digits"), ...) {
    if (length(stats <- x$stats)) {
        print(stats, digits = digits, ...)
    } else {
        cat("No error degrees of freedom\n\n")
        print(data.frame(Df = x$Df, row.names = x$row.names))
    }
    invisible(x)
}


