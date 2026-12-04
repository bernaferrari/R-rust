# GNU's kappa generic and methods — matrix input uses singular values for
# the exact arrangement, lm input rides its stored QR decomposition.
kappa <- function(z, ...) UseMethod("kappa")

kappa.default <- function(z, exact = FALSE, method = c("qr", "direct"), ...) {
    z <- as.matrix(z)
    d <- dim(z)
    if (!all(d)) return(0)
    if (exact) {
        s <- svd(z, nu = 0L, nv = 0L)$d
        return(if (s[1L]) s[1L] / s[length(s)] else Inf)
    }
    if (d[1L] != d[2L]) return(kappa.qr(qr(z), exact = FALSE, ...))
    inv <- solve(z)
    norm1 <- function(m) {
        nr <- nrow(m)
        nc <- ncol(m)
        best <- 0
        for (j in 1:nc) {
            acc <- 0
            for (i in 1:nr) acc <- acc + abs(m[i, j])
            if (acc > best) best <- acc
        }
        best
    }
    norm1(z) * norm1(inv)
}

kappa.lm <- function(z, ...) kappa.qr(z$qr, ...)

kappa.qr <- function(z, exact = FALSE, ...) {
    stopifnot(length(d <- dim(qr <- z$qr)) == 2L)
    R <- if (d[1L] > d[2L]) {
        qr[seq_len(d[2L]), , drop = FALSE]
    } else if (d[1L] < d[2L]) {
        qr[, seq_len(d[1L]), drop = FALSE]
    } else {
        qr
    }
    nr <- nrow(R)
    nc <- ncol(R)
    for (i in seq_len(nr)) {
        for (j in seq_len(nc)) {
            if (i > j) R[i, j] <- 0
        }
    }
    ## Exact condition numbers read the singular values of the triangular
    ## factor directly. The compact QR path is also a sound upper-triangular
    ## approximation for the non-exact fallback in this port.
    s <- svd(R, nu = 0L, nv = 0L)$d
    if (s[1L]) s[1L] / s[length(s)] else Inf
}
