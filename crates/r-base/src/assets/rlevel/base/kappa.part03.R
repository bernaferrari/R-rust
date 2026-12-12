kappa <- function (z, ...)
UseMethod("kappa")

kappa.default <- function (z, exact = FALSE, norm = NULL, method = c("qr", "direct"), inv_z = solve(z), triangular = FALSE,
    uplo = "U", ...)
{
    z <- as.matrix(z)
    if (!all(d <- dim(z)))
        return(0)
    nNorm <- is.null(norm)
    if (exact) {
        if (nNorm || norm == "2") {
            s <- svd(z, nu = 0L, nv = 0L)$d
            if (s[1])
                s[1]/s[length(s)]
            else Inf
        }
        else {
            if (nNorm)
                norm <- "1"
            norm(z, type = norm) * norm(inv_z, type = norm)
        }
    }
    else if (match.arg(method) == "qr" || d[1L] != d[2L])
        kappa.qr(qr(if (d[1L] < d[2L])
            t(z)
        else z), exact = FALSE, norm = norm, ...)
    else if (triangular)
        .kappa_tri(z, exact = FALSE, norm = norm, uplo = uplo, ...)
    else if (is.complex(z))
        1/.Internal(La_zgecon(z, if (nNorm) "1" else norm))
    else 1/.Internal(La_dgecon(z, if (nNorm) "1" else norm))
}

kappa.lm <- function (z, ...)
kappa.qr(z$qr, ...)

kappa.qr <- function (z, ...)
{
    stopifnot(length(d <- dim(qr <- z$qr)) == 2L)
    R <- if (d[1L] > d[2L])
        qr[seq_len(d[2L]), , drop = FALSE]
    else if (d[1L] < d[2L])
        qr[, seq_len(d[1L]), drop = FALSE]
    else qr
    R[lower.tri(R)] <- 0
    .kappa_tri(R, ...)
}

.kappa_tri <- function (z, exact = FALSE, LINPACK = TRUE, norm = NULL, uplo = "U", ...)
{
    if (!all(dim(z)))
        return(0)
    if (exact) {
        if (is.null(norm) || identical("2", norm)) {
            s <- svd(z, nu = 0L, nv = 0L)$d
            if (s[1])
                s[1]/s[length(s)]
            else Inf
        }
        else norm(z, type = norm) * norm(solve(z), type = norm)
    }
    else {
        p <- as.integer(nrow(z))
        if (is.na(p))
            stop("invalid nrow(z)")
        if (p != ncol(z))
            stop("triangular matrix should be square")
        if (is.null(norm))
            norm <- "1"
        else if (norm == "2") {
            warning("using 1-norm approximation for approximate 2-norm")
            norm <- "1"
        }
        else if (!match(toupper(norm), c("1", "O", "I"), 0L)) {
            warning(gettextf("norm=\"%s\" not available here; using norm=\"1\"", norm), domain = NA)
            norm <- "1"
        }
        if (is.complex(z))
            1/.Internal(La_ztrcon3(z, norm, uplo))
        else if (LINPACK) {
            if (norm == "I")
                z <- t(z)
            storage.mode(z) <- "double"
            1 / .Fortran(.F_dtrco, z, p, p, k = double(1), double(p),
                         if (uplo == "U") 1L else 0L)$k
        }
        else 1/.Internal(La_dtrcon3(z, norm, uplo))
    }
}
