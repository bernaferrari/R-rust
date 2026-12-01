# GNU's chkDots exactly as base/R/warnings.R — extra variadic arguments
# warn with the caller's call exactly as the lm.fit/lm.wfit wrappers arrange.
chkDots <- function(..., which.call = -1, allowed = character(0)) {
    if (nx <- ...length()) {
        if (!is.null(nms <- ...names())) {
            nms <- nms[!(nms %in% allowed)]
            nx <- length(nms)
            if (nx == 0L) return(invisible(NULL))
        }
        msg <- sprintf(ngettext(nx,
                                "In %s :\n extra argument %s will be disregarded",
                                "In %s :\n extra arguments %s will be disregarded"),
                       paste(deparse(sys.call(which.call), control = c()), collapse = "\n"),
                       paste(sQuote(nms), collapse = ", "))
        warning(warningCondition(msg, class = c("chkDotsWarning", "simpleWarning")))
    }
    invisible(NULL)
}

# dqrls's residual lattice through the registered QR primitives. qty's
# leading rank rows vanish before the inverse reflector pass; for matrix
# right-hand sides those are rows, not columns.
.lm.qr.resid <- function(qr, y) {
    k <- as.integer(qr$rank)
    if (k == 0L) return(y)
    qty <- qr.qty(qr, y)
    if (is.matrix(qty)) qty[seq_len(k), ] <- 0 else qty[seq_len(k)] <- 0
    qr.qy(qr, qty)
}

# GNU's lm.fit exactly — the pivoted dqrdc2/dqrsl least-squares arrangement,
# coefficients inverse-permuted and NA-padded by qr.coef, fitted values formed
# as y - residuals rather than by an independent design-matrix product.
lm.fit <- function(x, y, offset = NULL, method = "qr", tol = 1e-7,
                   singular.ok = TRUE, ...) {
    if (!is.matrix(x)) stop("'x' must be a matrix")
    n <- nrow(x)
    if (n == 0L) stop("0 (non-NA) cases")
    p <- ncol(x)
    if (p == 0L) {
        return(list(coefficients = numeric(), residuals = y,
                    fitted.values = 0 * y, rank = 0,
                    df.residual = length(y)))
    }
    ny <- NCOL(y)
    if (is.matrix(y) && ny == 1L) y <- drop(y)
    if (!is.null(offset)) y <- y - offset
    if (NROW(y) != n) stop("incompatible dimensions")
    if (method != "qr") {
        warning(gettextf("method = '%s' is not supported. Using 'qr'",
                         method), domain = NA)
    }
    chkDots(...)
    if (any(!is.finite(x))) stop("NA/NaN/Inf in 'x'")
    if (any(!is.finite(y))) stop("NA/NaN/Inf in 'y'")

    qz <- qr(x, tol = tol)
    if (!singular.ok && qz$rank < p) stop("singular fit encountered")
    coef <- qr.coef(qz, y)
    res <- .lm.qr.resid(qz, y)
    eff <- qr.qty(qz, y)
    fv <- y - res
    if (!is.null(offset)) fv <- fv + offset

    dn <- colnames(x) %||% paste0("x", 1L:p)
    r1 <- seq_len(qz$rank)
    nmeffects <- c(dn[qz$pivot[r1]], rep.int("", n - qz$rank))
    if (is.matrix(y)) {
        dimnames(coef) <- list(dn, colnames(y))
        dimnames(eff) <- list(nmeffects, colnames(y))
    } else {
        names(coef) <- dn
        names(eff) <- nmeffects
    }

    qrout <- list(qr = qz$qr, qraux = qz$qraux, pivot = qz$pivot,
                  tol = tol, rank = qz$rank)
    class(qrout) <- "qr"
    list(coefficients = coef, residuals = res, effects = eff,
         rank = qz$rank, fitted.values = fv, assign = attr(x, "assign"),
         qr = qrout, df.residual = n - qz$rank)
}

# GNU's lm.wfit exactly — rows scale by root weights before the same pivoted
# QR least-squares fit, residuals unscale, and zero-weight rows reconstruct
# through the fitted coefficient lattice.
lm.wfit <- function(x, y, w, offset = NULL, method = "qr", tol = 1e-7,
                    singular.ok = TRUE, ...) {
    if (!is.matrix(x)) stop("'x' must be a matrix")
    n <- nrow(x)
    if (n == 0L) stop("0 (non-NA) cases")
    ny <- NCOL(y)
    if (is.matrix(y) && ny == 1L) y <- drop(y)
    if (!is.null(offset)) y <- y - offset
    if (NROW(y) != n || length(w) != n) stop("incompatible dimensions")
    if (any(w < 0 | is.na(w))) stop("missing or negative weights not allowed")
    if (method != "qr") {
        warning(gettextf("method = '%s' is not supported. Using 'qr'",
                         method), domain = NA)
    }
    chkDots(...)
    x.asgn <- attr(x, "assign")
    zero.weights <- any(w == 0)
    if (zero.weights) {
        save.r <- y
        save.f <- y
        save.w <- w
        ok <- w != 0
        nok <- !ok
        w <- w[ok]
        x0 <- x[!ok, , drop = FALSE]
        x <- x[ok, , drop = FALSE]
        n <- nrow(x)
        y0 <- if (ny > 1L) y[!ok, , drop = FALSE] else y[!ok]
        y <- if (ny > 1L) y[ok, , drop = FALSE] else y[ok]
    }
    p <- ncol(x)
    if (p == 0L) {
        return(list(coefficients = numeric(), residuals = y,
                    fitted.values = 0 * y, weights = w, rank = 0,
                    df.residual = length(y)))
    }
    if (n == 0L) {
        return(list(coefficients = rep(NA_real_, p), residuals = y,
                    fitted.values = 0 * y, weights = w, rank = 0L,
                    df.residual = 0L))
    }

    wts <- sqrt(w)
    xw <- x * wts
    yw <- y * wts
    if (any(!is.finite(xw))) stop("NA/NaN/Inf in 'x'")
    if (any(!is.finite(yw))) stop("NA/NaN/Inf in 'y'")
    qz <- qr(xw, tol = tol)
    if (!singular.ok && qz$rank < p) stop("singular fit encountered")
    coef <- qr.coef(qz, yw)
    res <- .lm.qr.resid(qz, yw)
    eff <- qr.qty(qz, yw)

    dn <- colnames(x) %||% paste0("x", 1L:p)
    r1 <- seq_len(qz$rank)
    nmeffects <- c(dn[qz$pivot[r1]], rep.int("", n - qz$rank))
    if (is.matrix(y)) {
        dimnames(coef) <- list(dn, colnames(y))
        dimnames(eff) <- list(nmeffects, colnames(y))
    } else {
        names(coef) <- dn
        names(eff) <- nmeffects
    }

    res <- res / wts
    fv <- y - res
    weights <- w
    if (zero.weights) {
        coef[is.na(coef)] <- 0
        f0 <- x0 %*% coef
        if (ny > 1L) {
            save.r[ok, ] <- res
            save.r[nok, ] <- y0 - f0
            save.f[ok, ] <- fv
            save.f[nok, ] <- f0
        } else {
            save.r[ok] <- res
            save.r[nok] <- y0 - f0
            save.f[ok] <- fv
            save.f[nok] <- f0
        }
        res <- save.r
        fv <- save.f
        weights <- save.w
    }
    if (!is.null(offset)) fv <- fv + offset

    qrout <- list(qr = qz$qr, qraux = qz$qraux, pivot = qz$pivot,
                  tol = tol, rank = qz$rank)
    class(qrout) <- "qr"
    list(coefficients = coef, residuals = res, fitted.values = fv,
         effects = eff, weights = weights, rank = qz$rank,
         assign = x.asgn, qr = qrout, df.residual = n - qz$rank)
}
