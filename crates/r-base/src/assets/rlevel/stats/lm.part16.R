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

# GNU's lm.fit exactly — the pivoted dqrdc2/dqrsl least-squares arrangement,
# coefficients inverse-permuted and NA-padded by qr.coef, fitted values formed
# as y - residuals rather than by an independent design-matrix product.
lm.fit <- function (x, y, offset = NULL, method = "qr", tol = 1e-07,
                    singular.ok = TRUE, ...)
{
    if (is.null(n <- nrow(x))) stop("'x' must be a matrix")
    if(n == 0L) stop("0 (non-NA) cases")
    p <- ncol(x)
    if (p == 0L) {
        ## oops, null model
        return(list(coefficients = numeric(), residuals = y,
                    fitted.values = 0 * y, rank = 0,
                    df.residual = length(y)))
    }
    ## NCOL is only needed for a matrix response.
    if(is.matrix(y) && NCOL(y) == 1)
        y <- drop(y)
    if(!is.null(offset))
        y <- y - offset
    if (NROW(y) != n)
	stop("incompatible dimensions")
    if(!missing(method) && method != "qr")
	warning(gettextf("method = '%s' is not supported. Using 'qr'", method),
                domain = NA)
    if (...length()) chkDots(...)
    z <- .Call(C_Cdqrls, x, y, tol, FALSE)
    if(!singular.ok && z$rank < p) stop("singular fit encountered")
    ## Keep arithmetic in R so names, offsets and response methods are preserved.
    if (!z$pivoted && z$rank == p && !is.matrix(y) && !is.object(x)) {
        residuals <- z$residuals
        fitted <- y - residuals
        if (!is.null(offset)) fitted <- fitted + offset
        return(.Internal(rportLmResult(z, x, residuals, fitted, NULL)))
    }
    coef <- z$coefficients
    effects <- z$effects
    pivot <- z$pivot
    ## careful here: the rank might be 0
    dn <- colnames(x)
    if (is.null(dn)) dn <- paste0("x", 1L:p)
    effect.labels <- if (!z$pivoted && z$rank == p) dn else dn[pivot[seq_len(z$rank)]]
    nmeffects <- c(effect.labels, rep.int("", n - z$rank))
    if (is.matrix(y)) {
	if (z$rank < p) coef[(z$rank+1L):p, ] <- NA
	if(z$pivoted) coef[pivot, ] <- coef
	dimnames(coef) <- list(dn, colnames(y))
	dimnames(effects) <- list(nmeffects, colnames(y))
    } else {
	if (z$rank < p) coef[(z$rank+1L):p] <- NA
        ## avoid copy
	if(z$pivoted) coef[pivot] <- coef
	names(coef) <- dn
	names(effects) <- nmeffects
    }
    fitted <- y - z$residuals
    if (!is.null(offset)) fitted <- fitted + offset
    if (z$pivoted) colnames(z$qr) <- colnames(x)[z$pivot]
    qr <- list(qr=z$qr, qraux=z$qraux, pivot=pivot, tol=z$tol, rank=z$rank)
    class(qr) <- "qr"
    list(coefficients=coef, residuals=z$residuals, effects=effects,
         rank=z$rank, fitted.values=fitted, assign=attr(x, "assign"),
         qr=qr, df.residual=n - z$rank)
}


lm.wfit <- function (x, y, w, offset = NULL, method = "qr", tol = 1e-7,
                     singular.ok = TRUE, ...)
{
    if(is.null(n <- nrow(x))) stop("'x' must be a matrix")
    if(n == 0) stop("0 (non-NA) cases")
    ny <- NCOL(y)
    ## treat one-col matrix as vector
    if(is.matrix(y) && ny == 1L)
        y <- drop(y)
    if(!is.null(offset))
        y <- y - offset
    if (NROW(y) != n || length(w) != n)
	stop("incompatible dimensions")
    if (any(w < 0 | is.na(w)))
	stop("missing or negative weights not allowed")
    if(method != "qr")
	warning(gettextf("method = '%s' is not supported. Using 'qr'", method),
                domain = NA)
    chkDots(...)
    x.asgn <- attr(x, "assign")# save
    zero.weights <- any(w == 0)
    if (zero.weights) {
	save.r <- y
	save.f <- y
	save.w <- w
	ok <- w != 0
	nok <- !ok
	w <- w[ok]
	x0 <- x[!ok, , drop = FALSE]
	x <- x[ok,  , drop = FALSE]
	n <- nrow(x)
	y0 <- if (ny > 1L) y[!ok, , drop = FALSE] else y[!ok]
	y  <- if (ny > 1L) y[ ok, , drop = FALSE] else y[ok]
    }
    p <- ncol(x)
    if (p == 0) {
        ## oops, null model
        return(list(coefficients = numeric(), residuals = y,
                    fitted.values = 0 * y, weights = w, rank = 0L,
                    df.residual = length(y)))
    }
    if (n == 0) { # all cases have weight zero
        return(list(coefficients = rep(NA_real_, p), residuals = y,
                    fitted.values = 0 * y, weights = w, rank = 0L,
                    df.residual = 0L))
    }
    wts <- sqrt(w)
    z <- .Call(C_Cdqrls, x * wts, y * wts, tol, FALSE)
    if(!singular.ok && z$rank < p) stop("singular fit encountered")
    if (!zero.weights && !z$pivoted && z$rank == p && !is.matrix(y) && !is.object(x)) {
        residuals <- z$residuals / wts
        fitted <- y - residuals
        if (!is.null(offset)) fitted <- fitted + offset
        return(.Internal(rportLmResult(z, x, residuals, fitted, w)))
    }
    coef <- z$coefficients
    pivot <- z$pivot
    r1 <- seq_len(z$rank)
    dn <- colnames(x) %||% paste0("x", 1L:p)
    nmeffects <- c(dn[pivot[r1]], rep.int("", n - z$rank))
    r2 <- if(z$rank < p) (z$rank+1L):p else integer()
    if (is.matrix(y)) {
	coef[r2, ] <- NA
	if(z$pivoted) coef[pivot, ] <- coef
	dimnames(coef) <- list(dn, colnames(y))
	dimnames(z$effects) <- list(nmeffects,colnames(y))
    } else {
	coef[r2] <- NA
	if(z$pivoted) coef[pivot] <- coef
	names(coef) <- dn
	names(z$effects) <- nmeffects
    }
    z$coefficients <- coef
    z$residuals <- z$residuals/wts
    z$fitted.values <- y - z$residuals
    z$weights <- w
    if (zero.weights) {
	coef[is.na(coef)] <- 0
	f0 <- x0 %*% coef
	if (ny > 1) {
	    save.r[ok, ] <- z$residuals
	    save.r[nok, ] <- y0 - f0
	    save.f[ok, ] <- z$fitted.values
	    save.f[nok, ] <- f0
	}
	else {
	    save.r[ok] <- z$residuals
	    save.r[nok] <- y0 - f0
	    save.f[ok] <- z$fitted.values
	    save.f[nok] <- f0
	}
	z$residuals <- save.r
	z$fitted.values <- save.f
	z$weights <- save.w
    }
    if(!is.null(offset))
        z$fitted.values <- z$fitted.values + offset
    if(z$pivoted) colnames(z$qr) <- colnames(x)[z$pivot]
    qr <- z[c("qr", "qraux", "pivot", "tol", "rank")]
    c(z[c("coefficients", "residuals", "fitted.values", "effects",
	  "weights", "rank")],
      list(assign = x.asgn,
	   qr = structure(qr, class="qr"),
	   df.residual = n - z$rank))
}
