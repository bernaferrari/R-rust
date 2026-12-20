## GNU's qr lattice exactly as base/R/qr.R — LINPACK dqrdc2 by default,
## the pivoted GEQP3 arrangement for LAPACK and complex input.
qr <- function(x, ...) UseMethod("qr")

is.qr <- function(x) is.list(x) && inherits(x, "qr")

qr.default <- function(x, tol = 1e-7, LAPACK = FALSE, ...) {
    if (is.null(x)) stop("'data' must be of a vector type, was 'NULL'")
    x <- as.matrix(x)
    cplx <- is.complex(x)
    if (!cplx && !is.double(x)) storage.mode(x) <- "double"
    res <- .qr_factor(x, if (cplx || LAPACK) 0 else tol, cplx || LAPACK)
    dn <- dimnames(x)
    if (!is.null(dn)) {
        if (!is.null(dn[[2L]])) dn[[2L]] <- dn[[2L]][res$pivot]
        dimnames(res$qr) <- dn
    }
    if (!cplx && LAPACK) attr(res, "useLAPACK") <- TRUE
    class(res) <- "qr"
    res
}

qr.coef <- function(qr, y) {
    if (!is.qr(qr)) stop("first argument must be a QR decomposition")
    n <- nrow(qr$qr)
    p <- ncol(qr$qr)
    k <- qr$rank
    im <- is.matrix(y)
    if (!im) y <- as.matrix(y)
    ny <- ncol(y)
    if (nrow(y) != n) stop("'qr' and 'y' must have the same number of rows")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC && !is.complex(y)) storage.mode(y) <- "complex"
    if (!isC && !lap) storage.mode(y) <- "double"
    res <- .qr_apply(qr$qr, qr$qraux, k, y, "coef", isC || lap)
    coef <- matrix(if (isC) NA_complex_ else NA_real_, p, ny)
    if (k > 0L) coef[qr$pivot, ] <- res
    if (!is.null(nam <- colnames(qr$qr))) {
        rn <- rep.int(NA_character_, p)
        rn[qr$pivot] <- nam
        rownames(coef) <- rn
    }
    if (im && !is.null(nam <- colnames(y))) colnames(coef) <- nam
    if (im) coef else drop(coef)
}

qr.qy <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC || lap) {
        y <- as.matrix(y)
        return(.qr_apply(qr$qr, qr$qraux, qr$rank, y, "qy", TRUE))
    }
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    storage.mode(y) <- "double"
    .qr_apply(qr$qr, qr$qraux, qr$rank, y, "qy", FALSE)
}

qr.qty <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC || lap) {
        y <- as.matrix(y)
        return(.qr_apply(qr$qr, qr$qraux, qr$rank, y, "qty", TRUE))
    }
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    storage.mode(y) <- "double"
    .qr_apply(qr$qr, qr$qraux, qr$rank, y, "qty", FALSE)
}

qr.resid <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    if (is.complex(qr$qr)) stop("not implemented for complex 'qr'")
    if (isTRUE(attr(qr, "useLAPACK"))) stop("not supported for LAPACK QR")
    k <- as.integer(qr$rank)
    if (k == 0L) return(y)
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    qty <- qr.qty(qr, y)
    if (is.matrix(qty)) qty[seq_len(k), ] <- 0 else qty[seq_len(k)] <- 0
    qr.qy(qr, qty)
}

qr.fitted <- function(qr, y, k = qr$rank) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    if (is.complex(qr$qr)) stop("not implemented for complex 'qr'")
    if (isTRUE(attr(qr, "useLAPACK"))) stop("not supported for LAPACK QR")
    k <- as.integer(k)
    if (k > qr$rank) stop("'k' is too large")
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    qty <- qr.qty(qr, y)
    n <- nrow(qr$qr)
    if (k < n) {
        rest <- (k + 1):n
        if (is.matrix(qty)) qty[rest, ] <- 0 else qty[rest] <- 0
    }
    qr.qy(qr, qty)
}

qr.Q <- function(qr, complete = FALSE, Dvec) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    dqr <- dim(qr$qr)
    n <- dqr[1L]
    cmplx <- mode(qr$qr) == "complex"
    if (missing(Dvec))
        Dvec <- rep.int(if (cmplx) 1 + 0i else 1,
                        if (complete) n else min(dqr))
    D <- if (complete) diag(Dvec, n)
    else {
        ncols <- min(dqr)
        diag(Dvec[seq_len(ncols)], nrow = n, ncol = ncols)
    }
    qr.qy(qr, D)
}

qr.R <- function(qr, complete = FALSE) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    R <- qr$qr
    if (!complete)
        R <- R[seq.int(min(dim(R))), , drop = FALSE]
    R[row(R) > col(R)] <- 0
    R
}

qr.X <- function(qr, complete = FALSE,
                 ncol = if (complete) nrow(R) else min(dim(R))) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    pivoted <- !identical(qr$pivot, ip <- seq_along(qr$pivot))
    R <- qr.R(qr, complete = TRUE)
    if (pivoted && ncol < length(qr$pivot))
        stop("need larger value of 'ncol' as pivoting occurred")
    cmplx <- mode(R) == "complex"
    p <- as.integer(dim(R)[2L])
    if (is.na(p)) stop("invalid NCOL(R)")
    if (ncol < p)
        R <- R[, seq_len(ncol), drop = FALSE]
    else if (ncol > p) {
        tmp <- diag(if (!cmplx) 1 else 1 + 0i, nrow(R), ncol)
        tmp[, seq_len(p)] <- R
        R <- tmp
    }
    res <- qr.qy(qr, R)
    cn <- colnames(res)
    if (pivoted) {
        res[, qr$pivot] <- res[, ip]
        if (!is.null(cn)) colnames(res)[qr$pivot] <- cn[ip]
    }
    res
}

as.qr <- function(x) stop("you cannot be serious", domain = NA)

